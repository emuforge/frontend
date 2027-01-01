//! The front end with a server's library: pairing, the connection to it, what its settings page
//! asks of it, and getting a game that is started. Nothing here waits on the screen's thread.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use forge_app::clock::Instant;

use super::Front;
use crate::game_menu::{DiscChoice, FetchDisc};
use crate::home::{AwaitedSource, Question, Transfer};
use crate::live_rooms::{Ask, Asking, Line};
use crate::meta::Meta;
use crate::places;
use crate::remote::{Save, SavedGame};
use crate::save_picker::SaveAsk;
use crate::server_client::ServerClient;
use crate::server_download::{self, Plan};
use crate::server_files::GameFiles;
use crate::server_link::{RoomsWatch, ServerLink};
use crate::server_saves::GameSaves;
use crate::server_sync::{self, Failed, ServerSyncSnapshot};
use crate::settings::ServerProfile;
use crate::setup::Category;
use crate::signin::{self, SignInView};
use crate::stream_play::{self, Address, NotIn, Prepared, Way};
use forge_stream::room::Role;

/// How soon a server that did not answer is asked again.
const AGAIN: Duration = Duration::from_secs(5);

/// How often a game that is coming says how much of it is there.
const TELL: Duration = Duration::from_millis(250);

/// What was done on another thread. There are few of them, and none is kept.
#[allow(clippy::large_enum_variant)]
enum Done {
    Paired(Result<ServerProfile, Failed>),
    Synced(Box<Result<ServerSyncSnapshot, Failed>>),
    SignIn(Result<(SignInView, Option<String>), String>),
    Said(String),
    Told(String),
    Saves(String, Result<Vec<Save>, String>),
    AllSaves(Result<Vec<SavedGame>, String>),
    Quiet,
    Got {
        game: PathBuf,
        here: Result<PathBuf, String>,
        files: Option<GameFiles>,
        saves: Option<GameSaves>,
        /// What the player has to know of the saves.
        warning: Option<String>,
    },
    /// A game opened on the server, to play from there.
    Streaming(Box<Result<(Prepared, ServerProfile), String>>),
    /// Someone came into a room, or did not.
    CameIn(Arc<Way>, Box<Result<Prepared, NotIn>>),
    /// A scoped key was minted on the server.
    CreatedKey(Result<(crate::server_client::CreatedKey, String), String>),
    /// A Level 1 Profile Key was minted (from profile creation or regeneration).
    ProfileKeyMinted {
        res: Result<crate::server_client::CreatedProfileKey, String>,
        verb: &'static str,
        fallback_name: String,
    },
    /// Kids catalog updated on the server.
    KidsUpdated(Result<crate::access::KidsMutateReply, String>),
    /// Server library rescan completed with counts or error.
    Rescanned(Result<crate::server_client::RescanResult, String>),
}

/// A room to come into.
#[derive(Clone)]
struct Door {
    /// Its server. A guest there has no key.
    server: ServerProfile,
    room: String,
    title: String,
    wants: Option<Role>,
    invite: Option<String>,
}

/// Someone who comes into a room.
struct ComingIn {
    door: Door,
    way: Arc<Way>,
    /// The certificate that they are asked about.
    trusts: Option<String>,
}

/// A game that is coming from the server.
struct Coming {
    path: PathBuf,
    name: String,
    size: u64,
    there: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    told: Instant,
}

/// A game that comes to the own library.
struct Download {
    name: String,
    there: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    told: Instant,
    plan: Option<Plan>,
    step: Receiver<Step>,
}

enum Step {
    Planned(Result<Plan, String>),
    Saved(Result<(), String>),
}

/// What the front end has of a server.
#[derive(Default)]
pub(super) struct Server {
    link: Option<ServerLink>,
    /// The live rooms of the other servers that the app is paired with.
    watches: Vec<RoomsWatch>,
    coming_in: Option<ComingIn>,
    /// The addresses of servers that the player is a guest of, with the certificates that they
    /// trust until the app closes.
    trusted: Vec<String>,
    jobs: Vec<Receiver<Done>>,
    syncing: bool,
    /// When a server that did not answer is asked again.
    retry: Option<Instant>,
    coming: Option<Coming>,
    /// The game that comes to the own library. It goes on when another library is shown.
    download: Option<Download>,
    /// The files of the game that is played, while they are read on the server.
    files: Vec<GameFiles>,
    /// What it keeps.
    saves: Option<GameSaves>,
    /// The savestates of each of its discs that was in the drive.
    states: Vec<GameSaves>,
}

/// Whether a game's file is read on the server as it is needed. Others are small, or have to be
/// read whole before they start.
fn streams(file: &str) -> bool {
    let end = file.rsplit_once('.').map_or("", |(_, end)| end);
    ["chd", "iso", "cci", "xiso", "cue", "gdi", "cdi", "m3u", "rvz", "wia", "gcm", "ciso", "gcz"]
        .iter()
        .any(|kind| end.eq_ignore_ascii_case(kind))
}

/// Whether the file only names those that have the game.
fn is_of_several_files(file: &str) -> bool {
    let end = file.rsplit_once('.').map_or("", |(_, end)| end);
    ["cue", "gdi", "m3u"].iter().any(|kind| end.eq_ignore_ascii_case(kind))
}

impl Front {
    /// The server whose library is shown, or is to be shown.
    pub(super) fn server(&self) -> Option<ServerProfile> {
        let id = self.settings.active_server.as_deref()?;
        self.settings.servers.iter().find(|s| s.id == id).cloned()
    }

    fn in_background(&mut self, run: impl FnOnce() -> Done + Send + 'static) {
        let (send, done) = channel();
        let waker = self.waker.clone();
        let spawned = std::thread::Builder::new().name("server".into()).spawn(move || {
            let _ = send.send(run());
            waker.wake();
        });
        match spawned {
            Ok(_) => self.server.jobs.push(done),
            Err(e) => log::error!(target: "server", "{e}"),
        }
    }

    fn say_anywhere(&mut self, what: impl Into<String>) {
        let what = what.into();
        match &mut self.setup {
            Some(setup) => setup.said = Some(what),
            None => self.home.say(what),
        }
        self.changed = true;
    }

    /// **Pairs with a server** by what its settings page gives: `efk_...@address`, an
    /// `emuforge://pair` link, or the link for a browser.
    pub fn pair(&mut self, text: &str) {
        let text = text.trim().to_owned();
        if self.follow_link(&text) {
            return;
        }
        if crate::qr::parse_pairing(&text).is_err() {
            let msg = "Enter a valid server key and address (efr_...@host or efk_...@host).";
            if let Some(prompt) = self.setup.as_mut().and_then(|s| s.server_pair.as_mut()) {
                prompt.finish_error(msg);
                self.changed = true;
            } else {
                self.say_anywhere(msg);
            }
            return;
        }
        if let Some(prompt) = self.setup.as_mut().and_then(|s| s.server_pair.as_mut()) {
            prompt.begin_auth("Signing in with server key...");
            self.changed = true;
        } else {
            self.say_anywhere("Signing in with server key...");
        }
        self.in_background(move || Done::Paired(server_sync::pair(&text)));
    }

    /// Shows the library of a server of the settings, or the app's own (`None`).
    pub fn use_library(&mut self, server: Option<String>) {
        self.leave_server();
        self.settings.active_server = server;
        let _ = self.settings.write(&self.data);
        self.sync_server();
    }

    /// Gets the server's library, and connects to it.
    pub(super) fn sync_server(&mut self) {
        let Some(server) = self.server() else { return };
        crate::core_settings::find_stream_decodes();
        if std::mem::replace(&mut self.server.syncing, true) {
            return;
        }
        self.server.retry = None;
        // What is here is not the server's: that comes when it answers.
        if self.server.link.is_none() {
            if self.home.source.is_none() {
                self.home.set_remote_entries(Vec::new());
            }
            // What was wrong is still shown while it is asked again by itself.
            if self.home.source.as_ref().is_none_or(|source| source.name != server.name) {
                self.await_server(&server.name, None);
            }
        }
        let data = self.data.clone();
        self.in_background(move || Done::Synced(Box::new(server_sync::sync(&data, &server))));
    }

    fn await_server(&mut self, name: &str, why: Option<String>) {
        let started = why.is_none().then(Instant::now);
        self.home.source = Some(AwaitedSource { name: name.to_owned(), why, started });
        self.home.mark_changed();
        self.changed = true;
    }

    /// Shows the app's own library again.
    pub(super) fn leave_server(&mut self) {
        self.cancel_coming();
        self.stop_coming_in();
        self.home.rooms.left();
        let shown = self.server.link.take().is_some();
        self.server.syncing = false;
        self.server.retry = None;
        self.home.source = None;
        self.server.jobs.clear();
        self.server_mode = false;
        self.server_info = crate::setup::ServerInfo::default();
        self.home.set_permissions(crate::access::KeyPermissions::unrestricted());
        self.home.set_kids_games(self.settings.kids_games.clone());
        if shown {
            match Meta::open(&self.data, &self.data.join("library.sqlite"), self.settings.online) {
                Ok(mut meta) => {
                    meta.set_sgdb_options(self.settings.sgdb_options());
                    self.home.set_meta(meta);
                }
                Err(e) => log::error!(target: "app", "what is known of the games: {e}"),
            }
        }
        let folders = places::folders(&self.settings, &self.data);
        self.home.rescan(&folders);
        if let Some(setup) = &mut self.setup {
            setup.facts.server_mode = false;
            setup.facts.server_info = self.server_info.clone();
        }
    }

    /// Asks something of the server, and says how that went.
    pub(super) fn ask_server(
        &mut self,
        done: &'static str,
        ask: impl FnOnce(&ServerClient) -> Result<(), String> + Send + 'static,
    ) {
        let Some(server) = self.server() else {
            self.say_anywhere("Pair with a server first");
            return;
        };
        self.in_background(move || {
            let client = ServerClient::new(&server.url, &server.key);
            Done::Said(match ask(&client) {
                Ok(()) => done.into(),
                Err(e) => format!("The server did not do that: {e}"),
            })
        });
    }

    /// For what needs words from the player, which the server's own page asks for.
    pub(super) fn on_the_servers_page(&mut self) {
        self.say_anywhere("Open the server in a browser for this");
    }

    /// Looks at what the server's threads have done.
    pub(super) fn server_woken(&mut self) {
        let due = self.server.retry.is_some_and(|at| at <= Instant::now());
        if due || self.server.link.as_ref().is_some_and(ServerLink::library_changed) {
            self.sync_server();
        }
        if let Some(ev) = self.server.link.as_ref().and_then(ServerLink::take_rescan_event) {
            self.apply_server_rescan_status(&ev.status, ev.total, ev.added, ev.removed, ev.message);
        }
        let mut all = Vec::new();
        self.server.jobs.retain(|job| match job.try_recv() {
            Ok(done) => {
                all.push(done);
                false
            }
            Err(e) => e == std::sync::mpsc::TryRecvError::Empty,
        });
        for done in all {
            match done {
                Done::Paired(Ok(found)) => {
                    if let Some(setup) = &mut self.setup {
                        setup.server_pair = None;
                    }
                    self.paired(found);
                }
                Done::Paired(Err(Failed::Other(e))) => {
                    if let Some(prompt) = self.setup.as_mut().and_then(|s| s.server_pair.as_mut()) {
                        prompt.finish_error(e);
                        self.changed = true;
                    } else {
                        self.say_anywhere(format!("Not paired: {e}"));
                    }
                }
                Done::Paired(Err(unknown)) => {
                    if let Some(prompt) = self.setup.as_mut().and_then(|s| s.server_pair.as_mut()) {
                        prompt.busy = false;
                        prompt.status = None;
                        prompt.started_at = None;
                    }
                    self.ask_certificate(unknown);
                }
                Done::Synced(result) => {
                    self.server.syncing = false;
                    self.synced(*result);
                }
                Done::SignIn(result) => self.signin_came(result),
                Done::Said(what) => {
                    self.say_anywhere(what);
                    self.sync_server();
                }
                Done::Told(what) => self.say_anywhere(what),
                Done::Quiet => {}
                Done::Saves(file, saves) => {
                    self.saves_came(&file, saves);
                    // The page behind the list shows which one is in use.
                    if self.setup.as_ref().is_some_and(|s| s.category == Category::Saves) {
                        self.ask_saves(SaveAsk::All);
                    }
                }
                Done::AllSaves(saves) => self.all_saves_came(saves),
                Done::Streaming(opened) => match *opened {
                    Ok((prepared, server)) => self.play_stream(prepared, &server),
                    Err(e) => {
                        self.say_anywhere(format!("The game did not start on the server: {e}"))
                    }
                },
                Done::CameIn(way, came) => self.came_in(&way, *came),
                Done::CreatedKey(res) => match res {
                    Ok((created, fallback_name)) => {
                        let kname = created
                            .info
                            .as_ref()
                            .map(|i| i.name.clone())
                            .filter(|s| !s.is_empty())
                            .unwrap_or(fallback_name);
                        let kprof = created
                            .info
                            .as_ref()
                            .map(|i| i.profile.clone())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| self.server_info.current_profile_name.clone());
                        self.server_info.last_created_key = Some(created.key);
                        self.server_info.last_created_qr = Some(created.pairing_string);
                        self.server_info.last_created_browser_url = Some(created.browser_url);
                        self.server_info.last_created_key_name = Some(kname.clone());
                        self.server_info.last_created_key_profile = Some(kprof);
                        if let Some(setup) = &mut self.setup {
                            setup.facts.server_info = self.server_info.clone();
                            setup.qr_open = true;
                            setup.said = Some(format!("Created app key \"{kname}\""));
                        }
                        self.sync_server();
                        self.changed = true;
                    }
                    Err(e) => self.say_anywhere(format!("Could not create key: {e}")),
                },
                Done::ProfileKeyMinted { res, verb, fallback_name } => match res {
                    Ok(minted) => {
                        let pname = minted.profile_name();
                        let pname =
                            if pname.is_empty() { fallback_name.clone() } else { pname.to_owned() };
                        let kname = minted
                            .key_info
                            .as_ref()
                            .map(|i| i.name.clone())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| format!("{pname} Login Key"));
                        if !minted.key.is_empty() {
                            self.server_info.last_created_key = Some(minted.key);
                            self.server_info.last_created_qr = Some(minted.pairing_string);
                            self.server_info.last_created_browser_url = Some(minted.browser_url);
                            self.server_info.last_created_key_name = Some(kname);
                            self.server_info.last_created_key_profile = Some(pname.clone());
                        }
                        if let Some(setup) = &mut self.setup {
                            setup.facts.server_info = self.server_info.clone();
                            if self.server_info.last_created_key.is_some() {
                                setup.qr_open = true;
                            }
                            setup.said = Some(format!("{verb} \"{pname}\""));
                        }
                        self.sync_server();
                        self.changed = true;
                    }
                    Err(e) => self.say_anywhere(format!("Could not {verb}: {e}")),
                },
                Done::KidsUpdated(res) => match res {
                    Ok(reply) => {
                        self.server_info.kids_games = reply.keys.clone();
                        self.home.set_kids_games(reply.keys);
                        if let Some(setup) = &mut self.setup {
                            setup.facts.server_info = self.server_info.clone();
                        }
                        self.changed = true;
                    }
                    Err(e) => self.say_anywhere(format!("Could not update Kids list: {e}")),
                },
                Done::Rescanned(res) => match res {
                    Ok(summary) => {
                        self.finish_rescan(summary.format_message(), false);
                        self.sync_server();
                    }
                    Err(e) => {
                        self.finish_rescan(format!("Rescan failed: {e}"), true);
                    }
                },
                Done::Got { game, here, files, saves, warning } => {
                    // The player chose another game while this one was coming.
                    if self.server.coming.as_ref().is_none_or(|coming| coming.path != game) {
                        continue;
                    }
                    self.server.coming = None;
                    // What was played before has ended.
                    self.server.files = files.into_iter().collect();
                    self.home.streamed_disc = !self.server.files.is_empty();
                    crate::server_files::reset_buffering();
                    self.server.states = saves.iter().cloned().collect();
                    if here.is_ok() {
                        self.states_of(saves.clone());
                    }
                    self.server.saves = saves;
                    if let Some(warning) = warning {
                        self.home.say(warning);
                    }
                    match here {
                        Ok(here) => {
                            if let Some(id) = crate::remote::id_of(&game).map(str::to_owned) {
                                self.ask_server_quietly(move |client| client.record_play(&id));
                            }
                            let discs = self.server_discs(&game);
                            self.home.play_fetched(&game, here, discs);
                        }
                        Err(e) => self.say_anywhere(format!("The game did not come: {e}")),
                    }
                }
            }
        }
        self.rooms_woken();
        for ask in self.take_save_asks() {
            self.ask_saves(ask);
        }
        if let Some(game) = self.home.wants_game.take() {
            self.get_game(game);
        }
        if let Some(ask) = self.home.wants_stream.take() {
            self.open_stream(ask);
        }
        if let Some(game) = self.home.wants_download.take() {
            self.download_game(&game);
        }
        self.download_woken();
        if std::mem::take(&mut self.home.wants_cancel) {
            if self.server.coming.is_some() {
                self.cancel_coming();
            } else if let Some(download) = self.server.download.take() {
                download.stop.store(true, Ordering::Relaxed);
                self.home.say(format!("{} is not downloaded", download.name));
            }
        }
        self.show_transfer();
    }

    /// Shows how much is there of what is coming, now and then.
    fn show_transfer(&mut self) {
        self.home.downloading = self.server.download.is_some();
        let now = Instant::now();
        let transfer = if let Some(coming) = &mut self.server.coming {
            if coming.told.elapsed() < TELL {
                return;
            }
            coming.told = now;
            Some(Transfer {
                title: format!("Getting {}", coming.name),
                there: coming.there.load(Ordering::Relaxed),
                size: coming.size,
                to_play: true,
            })
        } else if let Some(download) = &mut self.server.download {
            // The player is asked whether to overwrite it.
            if download.plan.is_none() || download.told.elapsed() < TELL {
                return;
            }
            download.told = now;
            Some(Transfer {
                title: format!("Downloading {}", download.name),
                there: download.there.load(Ordering::Relaxed),
                size: download.plan.as_ref().map_or(0, |plan| plan.size),
                to_play: false,
            })
        } else {
            None
        };
        if self.home.transfer != transfer {
            self.home.transfer = transfer;
            self.home.mark_changed();
            self.changed = true;
        }
    }

    /// Looks at what a game is of, to download it to the own library.
    fn download_game(&mut self, path: &Path) {
        if !self.home.permissions.allow_download {
            self.say_anywhere("Downloads are disabled for this server key");
            return;
        }
        if let Some(download) = &self.server.download {
            let name = download.name.clone();
            self.say_anywhere(format!("{name} is being downloaded: one at a time"));
            return;
        }
        let Some(server) = self.server() else { return };
        // All discs of it.
        let mut paths: Vec<PathBuf> =
            self.home.discs_of(path).into_iter().map(|(_, path)| path).collect();
        if paths.is_empty() {
            paths.push(path.to_owned());
        }
        let is_of = |path: &PathBuf| {
            let id = crate::remote::id_of(path)?;
            self.server_games.iter().find(|game| game.id == id).cloned()
        };
        let games: Vec<_> = paths.iter().filter_map(is_of).collect();
        let beside: Vec<_> = (games.first().into_iter())
            .flat_map(|game| crate::remote::sets_beside(&self.server_games, game))
            .cloned()
            .collect();
        let name = self.home.name_at(path).unwrap_or_else(|| "The game".into());
        let (settings, data) = (self.settings.clone(), self.data.clone());
        let step = self.step(move || {
            let client = ServerClient::new(&server.url, &server.key);
            let file = data.join("library.sqlite");
            let known = |system, name: &str| crate::library::known_file(&file, system, name);
            let games = (games.as_slice(), beside.as_slice());
            Step::Planned(server_download::plan(&client, games, (&settings, &data), &known))
        });
        self.server.download = Some(Download {
            name,
            there: Arc::default(),
            stop: Arc::default(),
            told: Instant::now(),
            plan: None,
            step,
        });
    }

    /// Does a part of a download on another thread.
    fn step(&self, run: impl FnOnce() -> Step + Send + 'static) -> Receiver<Step> {
        let (send, step) = channel();
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            let _ = send.send(run());
            waker.wake();
        });
        step
    }

    fn download_woken(&mut self) {
        let answer = self.home.answered.take();
        let Some(download) = &mut self.server.download else { return };
        match download.step.try_recv() {
            Ok(Step::Planned(Ok(plan))) => {
                let first = plan.there.first().cloned();
                download.plan = Some(plan);
                let Some(first) = first else { return self.start_download() };
                let title = format!("Overwrite {}?", download.name);
                let detail = format!(
                    "It is in your library already: {}. The server's takes its place.",
                    first.display()
                );
                self.home.ask(Question { title, detail, yes: "Overwrite" });
            }
            Ok(Step::Planned(Err(e)) | Step::Saved(Err(e))) => {
                let name = download.name.clone();
                self.server.download = None;
                self.say_anywhere(format!("{name} is not downloaded: {e}"));
            }
            Ok(Step::Saved(Ok(()))) => {
                let folder = download.plan.as_ref().map(|plan| plan.folder.display().to_string());
                let said = format!("{} is in {}", download.name, folder.unwrap_or_default());
                self.server.download = None;
                // The own library may be shown by now.
                if !self.shows_server() && self.home.source.is_none() {
                    self.rescan_own();
                }
                self.say_anywhere(said);
            }
            Err(_) => match answer {
                Some(true) => self.start_download(),
                Some(false) => self.server.download = None,
                None => {}
            },
        }
    }

    fn start_download(&mut self) {
        let Some(server) = self.server() else {
            self.server.download = None;
            return;
        };
        let Some(download) = &self.server.download else { return };
        let Some(plan) = download.plan.clone() else { return };
        let (there, stop) = (download.there.clone(), download.stop.clone());
        let data = self.data.clone();
        let step = self.step(move || {
            let client = ServerClient::new(&server.url, &server.key);
            Step::Saved(server_download::run(&client, &plan, &data, &there, &stop))
        });
        if let Some(download) = &mut self.server.download {
            download.step = step;
        }
    }

    /// The game that was played ended.
    pub(super) fn server_game_ended(&mut self) {
        // Its files are closed on another thread: it notes there what came.
        self.home.streamed_disc = false;
        crate::server_files::reset_buffering();
        let files = std::mem::take(&mut self.server.files);
        if !files.is_empty() {
            std::thread::spawn(move || drop(files));
        }
        // The server's library starts the game with the disc that was in the drive, too.
        if let Some(id) = self.home.disc_put_in().and_then(crate::remote::id_of).map(str::to_owned)
        {
            self.ask_server_quietly(move |client| client.record_play(&id));
        }
        for states in std::mem::take(&mut self.server.states) {
            self.states_of(Some(states));
        }
        if let Some(saves) = self.server.saves.take() {
            self.in_background(move || match saves.after() {
                Ok(()) => Done::Quiet,
                Err(e) => {
                    log::warn!(target: "server", "saves: {e}");
                    Done::Told("The save stays here, and goes to the server the next time".into())
                }
            });
        }
    }

    /// Makes a game's savestates the same here and on the server.
    fn states_of(&mut self, saves: Option<GameSaves>) {
        if !self.home.permissions.allow_save_sync || !self.home.permissions.allows_save_states() {
            return;
        }
        let Some(saves) = saves else { return };
        self.in_background(move || {
            if let Err(e) = saves.states() {
                log::info!(target: "server", "savestates: {e}");
            }
            Done::Quiet
        });
    }

    /// The discs of the game that has this file, which come when they are chosen.
    fn server_discs(&mut self, playing: &Path) -> Vec<DiscChoice> {
        if let Some(discs) = crate::library::playlist_discs(playing) {
            // They are beside it, and are read as it is.
            return (discs.into_iter())
                .map(|(name, path)| {
                    let at = path.clone();
                    let fetch: FetchDisc =
                        Arc::new(move |_, _| crate::server_files::warm(&at).map(|()| at.clone()));
                    DiscChoice { name, path, fetch: Some(fetch) }
                })
                .collect();
        }
        let discs = self.home.discs_of(playing);
        let (Some(server), false) = (self.server(), discs.is_empty()) else { return Vec::new() };
        let mut choices = Vec::new();
        for (name, path) in discs {
            let id = crate::remote::id_of(&path).unwrap_or_default();
            let Some(game) = self.server_games.iter().find(|g| g.id == id).cloned() else {
                continue;
            };
            let (file, known) = (game.id.clone(), game.game.clone());
            let client = ServerClient::new(&server.url, &server.key);
            let (data, server_id, at) = (self.data.clone(), server.id.clone(), path.clone());
            let fetch: FetchDisc = if streams(&game.file) {
                if path != playing {
                    let cache = server_sync::cached_rom(&data, &server_id, &game);
                    let cache = cache.parent().map(Path::to_owned).unwrap_or_default();
                    self.server.files.push(GameFiles::open(client, game.id, &path, cache));
                }
                Arc::new(move |_, _| crate::server_files::warm(&at).map(|()| at.clone()))
            } else {
                Arc::new(move |there, stop| {
                    server_sync::ensure_cached_rom(&client, &data, &server_id, &game, &mut |n| {
                        there.store((n * 100 / game.size.max(1)) as u32, Ordering::Relaxed);
                        !stop.load(Ordering::Relaxed)
                    })
                })
            };
            // Its states are here when it is put in, as they come for a game that is started.
            let what = known.map(|game| game.id).unwrap_or_default();
            let states = (path != playing)
                .then(|| self.server.saves.as_ref().map(|saves| saves.of_disc(file, what)))
                .flatten();
            self.server.states.extend(states.clone());
            let fetch: FetchDisc = Arc::new(move |there, stop| {
                let here = fetch(there, stop)?;
                if let Some(states) = states.clone() {
                    std::thread::spawn(move || {
                        if let Err(e) = states.states() {
                            log::info!(target: "server", "savestates: {e}");
                        }
                    });
                }
                Ok(here)
            });
            choices.push(DiscChoice { name, path, fetch: Some(fetch) });
        }
        choices
    }

    fn ask_saves(&mut self, ask: SaveAsk) {
        if !self.home.permissions.allow_save_sync {
            self.say_anywhere("Save sync is disabled for this account");
            return;
        }
        if matches!(ask, SaveAsk::Delete { .. }) && !self.home.permissions.allows_save_delete() {
            self.say_anywhere("Deleting saves is disabled for this key");
            return;
        }
        let Some(server) = self.server() else { return };
        self.in_background(move || {
            let client = ServerClient::new(&server.url, &server.key);
            let (file, done) = match ask {
                SaveAsk::All => return Done::AllSaves(client.all_saves()),
                SaveAsk::Of { file } => (file, Ok(())),
                SaveAsk::Use { file, id } => (file, client.use_save(id)),
                SaveAsk::Delete { file, id } => (file, client.delete_save(id)),
            };
            let saves = done.and_then(|()| client.saves(&file));
            Done::Saves(file, saves)
        });
    }

    /// When it has to look again by itself.
    pub(super) fn server_next(&self) -> Option<Instant> {
        // What a press asked for is looked at right after it.
        let asked = self.home.wants_game.is_some()
            || self.home.wants_stream.is_some()
            || !self.home.save_asks.is_empty()
            || self.home.rooms.asks()
            || self.not_shown().any(|s| self.server.watches.iter().all(|w| w.server != s.id))
            || self.home.wants_download.is_some()
            || self.home.wants_cancel
            || self.home.answered.is_some()
            || self.setup.as_ref().is_some_and(|setup| !setup.saves.asks.is_empty());
        if asked {
            return Some(Instant::now());
        }
        let told = self.server.coming.as_ref().map(|coming| coming.told + TELL);
        let download = (self.server.download.as_ref())
            .filter(|download| download.plan.is_some() && told.is_none())
            .map(|download| download.told + TELL);
        [told, download, self.server.retry].into_iter().flatten().min()
    }

    /// Whether the library is a server's.
    pub(super) fn shows_server(&self) -> bool {
        self.server.link.is_some()
    }

    fn ask_server_quietly(
        &mut self,
        ask: impl FnOnce(&ServerClient) -> Result<(), String> + Send + 'static,
    ) {
        let Some(server) = self.server() else { return };
        std::thread::spawn(move || {
            if let Err(e) = ask(&ServerClient::new(&server.url, &server.key)) {
                log::info!(target: "server", "{e}");
            }
        });
    }

    fn paired(&mut self, found: ServerProfile) {
        let servers = &mut self.settings.servers;
        let same =
            |s: &&mut ServerProfile| s.address() == found.address() && s.profile == found.profile;
        let id = match servers.iter_mut().find(same) {
            Some(known) => {
                known.url = found.url;
                known.key = found.key;
                known.id.clone()
            }
            None => {
                let id = (1..)
                    .map(|n| format!("srv-{n}"))
                    .find(|id| servers.iter().all(|s| s.id != *id))
                    .unwrap_or_default();
                servers.push(ServerProfile { id: id.clone(), ..found });
                id
            }
        };
        self.settings.active_server = Some(id);
        // Another server's library may be shown: this one's connection is a new one.
        self.server.link = None;
        self.keep();
        self.sync_server();
    }

    /// Asks the player if they accept a server's certificate. They pair with it when they do.
    fn ask_certificate(&mut self, unknown: Failed) {
        let Failed::Certificate { sha256, url, key, changed } = unknown else { return };
        if self.setup.as_ref().is_none_or(|s| s.category != Category::Server) {
            self.open_settings(Some(Category::Server));
        }
        let pairing =
            crate::qr::pairing_text(&key, &crate::server_tls::with_certificate(&url, &sha256));
        if let Some(setup) = &mut self.setup {
            setup.ask_certificate(&url, &sha256, changed, pairing);
        }
        self.changed = true;
    }

    fn synced(&mut self, result: Result<ServerSyncSnapshot, Failed>) {
        let found = match result {
            Ok(found) => found,
            Err(unknown @ Failed::Certificate { .. }) => {
                if let Some(server) = self.server().filter(|_| self.server.link.is_none()) {
                    self.await_server(
                        &server.name,
                        Some("Its certificate is not accepted yet.".into()),
                    );
                }
                return self.ask_certificate(unknown);
            }
            Err(Failed::Other(e)) => {
                let name = self.server().map_or_else(|| "The server".into(), |s| s.name);
                if self.server.link.is_some() {
                    self.say_anywhere(format!("{name} cannot be reached: {e}"));
                } else {
                    // Which address it was says nothing to a player.
                    let why = e.strip_prefix("GET ").and_then(|e| Some(e.split_once(": ")?.1));
                    self.await_server(&name, Some(why.unwrap_or(&e).to_owned()));
                    self.server.retry = Some(Instant::now() + AGAIN);
                }
                return;
            }
        };
        // The player may have gone to another library in the meantime.
        let Some(server) = self.server().filter(|s| s.id == found.server_id) else { return };
        if self.server.link.as_ref().is_none_or(|link| link.server != server.id) {
            let (mut meta, remote) = Meta::remote();
            let client = ServerClient::new(&server.url, &server.key);
            let link = ServerLink::open(server.id.clone(), client, self.data.clone(), remote);
            self.server.link = Some(link);
            // What another person or server has says nothing of this one's.
            self.home.set_remote_entries(Vec::new());
            meta.set_sgdb_options(self.settings.sgdb_options());
            self.home.set_meta(meta);
            self.say_anywhere(format!("{}: {} games", server.name, found.games.len()));
        }
        self.home.source = None;
        self.home.set_remote_entries(server_sync::to_entries(&found.games));
        self.server_games = found.games;
        let mut info = found.info;
        // Keep one-time created key banner visible across background refreshes until dismissed.
        if info.last_created_key.is_none() && self.server_info.last_created_key.is_some() {
            info.last_created_key = self.server_info.last_created_key.clone();
            info.last_created_qr = self.server_info.last_created_qr.clone();
            info.last_created_browser_url = self.server_info.last_created_browser_url.clone();
            info.last_created_key_name = self.server_info.last_created_key_name.clone();
            info.last_created_key_profile = self.server_info.last_created_key_profile.clone();
        }
        self.home.set_permissions(info.permissions.clone());
        self.home.set_kids_games(info.kids_games.clone());
        self.server_info = info;
        self.server_mode = true;
        if let Some((streams, cores)) = found.streams {
            self.home.server_streaming = streams && self.home.permissions.allow_stream;
            self.home.server_stream_cores = cores.into_iter().collect();
        }
        if found.webtransport && self.home.server_streaming {
            let client = ServerClient::new(&server.url, &server.key);
            stream_play::probe_server_async(Address::of(&client));
        } else {
            crate::core_settings::set_stream_webtransport_available(false);
        }
        if let Some(setup) = &mut self.setup {
            setup.facts.server_mode = true;
            setup.facts.server_info = self.server_info.clone();
            setup.note_server_accounts();
        }
        self.trigger_core_sync();
        self.changed = true;
    }

    /// Opens a game on the server, in a room that this device hosts, off the window's thread.
    fn open_stream(&mut self, ask: crate::stream_play::Ask) {
        if !self.home.permissions.allow_stream {
            self.say_anywhere("Streaming is disabled for this server key");
            return;
        }
        if ask.listed && !self.home.permissions.allow_multiplayer {
            self.say_anywhere("Multiplayer rooms are disabled for this server key");
            return;
        }
        let Some(server) = self.server() else {
            self.say_anywhere("Pair with a server first");
            return;
        };
        let waker = self.waker.clone();
        let data = self.data.clone();
        self.in_background(move || {
            let client = ServerClient::new(&server.url, &server.key);
            let opened = stream_play::open_with_data(&client, &ask, Some(&data), waker);
            if let Err(e) = &opened {
                log::warn!(target: "server", "{}: did not open on the server: {e}", ask.title);
            }
            Done::Streaming(Box::new(opened.map(|prepared| (prepared, server))))
        });
    }

    /// A game that was opened on the server plays, with its room in the menu.
    fn play_stream(&mut self, prepared: Prepared, server: &ServerProfile) {
        log::info!(target: "server", "{}: plays from the server, room {}", prepared.title, prepared.link.id);
        let hosting = crate::stream_play::hosting(&prepared.welcome);
        let hello = prepared.opened.hello.clone();
        let base = crate::server_tls::split(&server.url).0.trim_end_matches('/').to_owned();
        let room = prepared.link.id.clone();
        let address = |token: &str| format!("{base}/#room={room}&invite={token}");
        let view =
            crate::room_menu::RoomView::welcome(prepared.welcome, address).map(|(mut view, _)| {
                let name =
                    |file: &str| file.rsplit_once('.').map_or(file, |(name, _)| name).to_owned();
                // Those of another server than the one that is shown are not known here.
                if self.settings.active_server.as_ref() == Some(&server.id) {
                    let games = self.server_games.iter();
                    view.games = games.map(|g| (g.id.clone(), name(&g.file))).collect();
                }
                view
            });
        let title = prepared.title.clone();
        let file = prepared.file.clone();
        let playing = crate::stream_play::Playing::new(
            prepared.opened,
            prepared.link,
            prepared.title,
            room.clone(),
            hosting,
        );
        playing.set_server(&server.url, &server.key);
        playing.set_save_sync(self.home.permissions.allow_save_sync);
        match playing.core(&hello) {
            Ok(core) => self.home.play_stream(title, file, core, view, playing),
            Err(e) => {
                self.say_anywhere(format!("The game on the server cannot be played here: {e}"))
            }
        }
    }

    fn cancel_coming(&mut self) {
        if let Some(coming) = self.server.coming.take() {
            coming.stop.store(true, Ordering::Relaxed);
            self.home.transfer = None;
            self.home.mark_changed();
        }
    }

    fn get_game(&mut self, path: PathBuf) {
        if self.server.coming.as_ref().is_some_and(|coming| coming.path == path) {
            return;
        }
        self.cancel_coming();
        let Some(server) = self.server() else { return };
        let id = crate::remote::id_of(&path).unwrap_or_default();
        let Some(game) = self.server_games.iter().find(|g| g.id == id).cloned() else {
            self.say_anywhere("The server does not have this game any more");
            return;
        };
        let system = crate::system(&game.system);
        let core =
            system.and_then(|at| crate::SYSTEMS[at].emulator_id()).and_then(crate::cores::loaded);
        let streams = streams(&game.file) && core.is_some_and(|core| core.reads_sources());
        if !streams && is_of_several_files(&game.file) {
            self.say_anywhere(
                "This game is of several files, which needs a newer build of its core",
            );
            return;
        }
        let (there, stop) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
        self.server.coming = Some(Coming {
            path: path.clone(),
            name: self.home.name_at(&path).unwrap_or_else(|| game.file.clone()),
            // A disc that is read as it is needed does not come whole.
            size: if streams { 0 } else { game.size },
            there: there.clone(),
            stop: stop.clone(),
            told: Instant::now(),
        });
        let data = self.data.clone();
        let saves = if self.home.permissions.allow_save_sync {
            core.map(|core| {
                let (name, build) = (core.name.clone(), core.commit.clone());
                let build = build.unwrap_or_else(|| core.version.clone());
                let folder = crate::core_settings::core_data_dir(&self.data, self.android, &name);
                let known = game.game.as_ref().map(|game| game.id.clone()).unwrap_or_default();
                let (data, server, game) = (data.clone(), server.clone(), game.clone());
                // A file that is here says what it is as the core sees it, which its save is named by.
                move |here: Option<&std::path::Path>| {
                    let id = here.and_then(|here| core.identify(here).ok()).map_or(known, |g| g.id);
                    let client = ServerClient::new(&server.url, &server.key);
                    let saves = GameSaves::new(
                        client,
                        data,
                        server.id,
                        (game.id, game.system, id),
                        (name, build, folder),
                    );
                    let warning = saves.before().err().map(|e| {
                        log::warn!(target: "server", "saves: {e}");
                        "The server's save did not come: this plays on with the one here".to_owned()
                    });
                    (saves, warning)
                }
            })
        } else {
            None
        };
        if streams {
            let cache = server_sync::cached_rom(&data, &server.id, &game);
            let cache = cache.parent().map(std::path::Path::to_owned).unwrap_or_default();
            self.in_background(move || {
                server_sync::make_room(&data, &cache);
                let client = ServerClient::new(&server.url, &server.key);
                let files = GameFiles::open(client, game.id, &path, cache);
                let here = crate::server_files::warm(&path).map(|()| path.clone());
                let (saves, warning) = saves.map(|saves| saves(None)).unzip();
                let warning = warning.flatten();
                Done::Got { game: path, here, files: Some(files), saves, warning }
            });
            return;
        }
        let beside = crate::remote::sets_beside(&self.server_games, &game);
        let beside: Vec<_> = beside.into_iter().cloned().collect();
        self.in_background(move || {
            server_sync::make_room(&data, std::path::Path::new(""));
            let client = ServerClient::new(&server.url, &server.key);
            let here =
                server_sync::ensure_cached_rom(&client, &data, &server.id, &game, &mut |n| {
                    there.store(n, Ordering::Relaxed);
                    !stop.load(Ordering::Relaxed)
                })
                .and_then(|here| {
                    let going = &mut |_| !stop.load(Ordering::Relaxed);
                    server_sync::ensure_beside(&client, &here, &beside, going).map(|()| here)
                });
            let (saves, warning) = saves.map(|saves| saves(here.as_deref().ok())).unzip();
            let warning = warning.flatten();
            Done::Got { game: path, here, files: None, saves, warning }
        });
    }

    /// The servers that this device is paired with and whose library is not the one shown.
    fn not_shown(&self) -> impl Iterator<Item = &ServerProfile> {
        let link = self.server.link.as_ref().map(|link| &link.server);
        let active = self.settings.active_server.as_ref();
        let servers = self.settings.servers.iter();
        servers.filter(move |s| link != Some(&s.id) && active != Some(&s.id))
    }

    /// Keeps an eye on the live rooms of each server that this device is paired with, and does what
    /// was chosen on their screen.
    fn rooms_woken(&mut self) {
        let mut changed = false;
        let watched: Vec<ServerProfile> = self.not_shown().cloned().collect();
        self.server.watches.retain(|watch| {
            watched
                .iter()
                .any(|s| s.id == watch.server && (&s.url, &s.key) == (&watch.with.0, &watch.with.1))
        });
        for server in watched {
            if self.server.watches.iter().all(|watch| watch.server != server.id) {
                let with = (server.url, server.key);
                let watch = RoomsWatch::open(server.id, with, self.waker.clone());
                self.server.watches.push(watch);
            }
        }
        let known: Vec<String> = self.settings.servers.iter().map(|s| s.id.clone()).collect();
        changed |= self.home.rooms.only(&known);
        for server in &self.settings.servers {
            let news = match &self.server.link {
                Some(link) if link.server == server.id => link.rooms_news(),
                _ => (self.server.watches.iter())
                    .find(|watch| watch.server == server.id)
                    .map(RoomsWatch::rooms_news)
                    .unwrap_or_else(|| {
                        // Its library is on its way, or does not come.
                        let why = self.home.source.as_ref().and_then(|source| source.why.as_ref());
                        (why.map(|_| Line::Lost), None)
                    }),
            };
            let (id, name, rooms) = (&server.id, &server.name, &mut self.home.rooms);
            changed |= match news {
                (_, Some(list)) => rooms.came(id, name, list),
                (Some(line), None) => rooms.connected(id, name, line),
                (None, None) => rooms.known(id, name),
            };
        }
        if let Some(says) = self.server.coming_in.as_ref().and_then(|coming| coming.way.says()) {
            self.home.rooms.told(Some(Asking::Waiting(says)));
            changed = true;
        }
        for ask in self.home.rooms.take_asks() {
            changed = true;
            match ask {
                Ask::Join { server, room, title, wants } => {
                    let Some(server) =
                        self.settings.servers.iter().find(|s| s.id == server).cloned()
                    else {
                        continue;
                    };
                    let wants = wants
                        .map(|wants| if wants == "player" { Role::Player } else { Role::Viewer });
                    self.come_in(Door { server, room, title, wants, invite: None });
                }
                Ask::Link => {
                    #[cfg(target_os = "android")]
                    {
                        self.scan = true;
                    }
                    #[cfg(not(target_os = "android"))]
                    {
                        let text = forge_app::shell::read_clipboard().unwrap_or_default();
                        if !self.follow_link(&text) {
                            let says = "Copy the link of a room first, then press Join by link";
                            self.home.rooms.told(Some(Asking::Said(says.into())));
                        }
                    }
                }
                Ask::Cancel => self.stop_coming_in(),
                Ask::Trust => {
                    let coming = self.server.coming_in.take();
                    if let Some(ComingIn { mut door, trusts: Some(sha256), .. }) = coming {
                        door.server.url =
                            crate::server_tls::with_certificate(&door.server.url, &sha256);
                        self.server.trusted.push(door.server.url.clone());
                        self.come_in(door);
                    }
                }
            }
        }
        if changed {
            self.home.mark_changed();
            self.changed = true;
        }
    }

    /// **Comes into the room of a link** (`<server>/#room=<id>&invite=<token>`), as the profile
    /// that this device has there, or else as a guest. Whether the text is such a link.
    pub fn follow_link(&mut self, text: &str) -> bool {
        let Some((url, room, invite)) = crate::live_rooms::parse_link(text) else { return false };
        let is_it = |other: &str| {
            crate::server_tls::split(other).0.trim_end_matches('/').eq_ignore_ascii_case(&url)
        };
        let known = self.settings.servers.iter().find(|s| is_it(&s.url)).cloned();
        let server = known.unwrap_or_else(|| {
            let trusted = self.server.trusted.iter().find(|other| is_it(other));
            ServerProfile { url: trusted.unwrap_or(&url).clone(), ..ServerProfile::default() }
        });
        self.setup = None;
        let says = "Coming in...".to_owned();
        self.home.rooms.told(Some(Asking::Waiting(says)));
        self.come_in(Door {
            server,
            room,
            title: String::new(),
            wants: None,
            invite: Some(invite),
        });
        self.home.mark_changed();
        self.changed = true;
        true
    }

    fn come_in(&mut self, door: Door) {
        if let Some(before) = self.server.coming_in.take() {
            before.way.stop();
        }
        let (way, waker) = (Arc::new(Way::default()), self.waker.clone());
        self.server.coming_in =
            Some(ComingIn { door: door.clone(), way: way.clone(), trusts: None });
        let data = self.data.clone();
        self.in_background(move || {
            let client = ServerClient::new(&door.server.url, &door.server.key);
            let (address, invite) = (Address::of(&client), door.invite.as_deref());
            let (room, title) = (&door.room, &door.title);
            let came = stream_play::join_with_data(
                &address,
                room,
                invite,
                door.wants,
                title,
                Some(&data),
                waker,
                &way,
            );
            if let Err(e) = &came {
                log::info!(target: "server", "did not come into the room {room}: {e:?}");
            }
            Done::CameIn(way, Box::new(came))
        });
    }

    fn stop_coming_in(&mut self) {
        if let Some(coming) = self.server.coming_in.take() {
            coming.way.stop();
        }
    }

    fn came_in(&mut self, way: &Arc<Way>, came: Result<Prepared, NotIn>) {
        // Someone who did not wait is out again: the room's socket closes with what came.
        let Some(coming) = self.server.coming_in.take_if(|coming| Arc::ptr_eq(&coming.way, way))
        else {
            return;
        };
        let asking = match came {
            Ok(prepared) => {
                self.setup = None;
                self.home.rooms.left();
                return self.play_stream(prepared, &coming.door.server);
            }
            Err(NotIn::Stopped) => None,
            Err(why @ (NotIn::Said(_) | NotIn::Gone)) => Some(Asking::Said(why.into())),
            // A server that this device is paired with has its own question, with its settings.
            Err(NotIn::Certificate(sha256)) if !coming.door.server.key.is_empty() => {
                self.home.rooms.left();
                let (url, accepted) = crate::server_tls::split(&coming.door.server.url);
                return self.ask_certificate(Failed::Certificate {
                    sha256,
                    url: url.to_owned(),
                    key: coming.door.server.key.clone(),
                    changed: accepted.is_some(),
                });
            }
            Err(NotIn::Certificate(sha256)) => {
                let server = crate::server_tls::split(&coming.door.server.url).0.to_owned();
                self.server.coming_in = Some(ComingIn { trusts: Some(sha256.clone()), ..coming });
                Some(Asking::Certificate { server, sha256 })
            }
        };
        self.home.rooms.told(asking);
        self.home.mark_changed();
        self.changed = true;
    }

    pub(super) fn create_server_key(&mut self, req: crate::access::CreateKeyRequest) {
        let Some(server) = self.server() else {
            self.say_anywhere("Pair with a server first");
            return;
        };
        let fallback_name = req.name.clone();
        self.in_background(move || {
            let client = ServerClient::new(&server.url, &server.key);
            Done::CreatedKey(client.create_key_with(&req).map(|c| (c, fallback_name)))
        });
    }

    pub(super) fn create_server_profile(&mut self, req: crate::access::CreateProfileRequest) {
        let Some(server) = self.server() else {
            self.say_anywhere("Pair with a server first");
            return;
        };
        let fallback_name = req.name.clone();
        self.in_background(move || {
            let client = ServerClient::new(&server.url, &server.key);
            Done::ProfileKeyMinted {
                res: client.create_profile_with(&req),
                verb: "Created profile",
                fallback_name,
            }
        });
    }

    pub(super) fn regenerate_server_profile_key(&mut self, id: String) {
        let Some(server) = self.server() else {
            self.say_anywhere("Pair with a server first");
            return;
        };
        let fallback_name = self
            .server_info
            .profiles
            .iter()
            .find(|p| p.id == id)
            .map_or_else(|| id.clone(), |p| p.name.clone());
        self.in_background(move || {
            let client = ServerClient::new(&server.url, &server.key);
            Done::ProfileKeyMinted {
                res: client.regenerate_profile_key(&id),
                verb: "Regenerated login key for",
                fallback_name,
            }
        });
    }

    pub(super) fn update_server_profile(
        &mut self,
        id: String,
        req: crate::access::UpdateProfileRequest,
    ) {
        let Some(server) = self.server() else {
            self.say_anywhere("Pair with a server first");
            return;
        };
        self.in_background(move || {
            let client = ServerClient::new(&server.url, &server.key);
            Done::Said(match client.update_profile_policy(&id, &req) {
                Ok(val) => {
                    let pname = val
                        .pointer("/profile/name")
                        .or_else(|| val.get("name"))
                        .and_then(serde_json::Value::as_str)
                        .or(req.name.as_deref())
                        .unwrap_or("profile");
                    format!("Saved profile \"{pname}\"")
                }
                Err(e) => format!("Could not update profile: {e}"),
            })
        });
    }

    pub(super) fn revoke_server_profile_keys(&mut self, id: String) {
        let Some(server) = self.server() else {
            self.say_anywhere("Pair with a server first");
            return;
        };
        self.in_background(move || {
            let client = ServerClient::new(&server.url, &server.key);
            Done::Said(match client.revoke_profile_keys(&id) {
                Ok(0) => "No active keys to revoke.".into(),
                Ok(1) => "Revoked 1 key under profile.".into(),
                Ok(n) => format!("Revoked {n} keys under profile."),
                Err(e) => format!("Could not revoke profile keys: {e}"),
            })
        });
    }

    pub(super) fn sync_kids_toggle(&mut self, toggle: crate::home::KidsGameToggle) {
        let Some(server) = self.server() else { return };
        self.in_background(move || {
            let client = ServerClient::new(&server.url, &server.key);
            let res = if toggle.add {
                client.add_kids_game(
                    Some(&toggle.key),
                    toggle.game_id.as_deref(),
                    Some(&toggle.system),
                    Some(&toggle.title),
                    None,
                )
            } else {
                client.remove_kids_game(Some(&toggle.key), toggle.game_id.as_deref(), None)
            };
            Done::KidsUpdated(res)
        });
    }

    pub(super) fn rescan_server(&mut self) {
        let Some(server) = self.server() else {
            self.finish_rescan("No server connected".into(), true);
            return;
        };
        self.in_background(move || {
            let client = ServerClient::new(&server.url, &server.key);
            Done::Rescanned(client.rescan())
        });
    }

    pub(super) fn refresh_signin(&mut self) {
        let Some(server) = self.server() else { return };
        self.in_background(move || {
            let client = ServerClient::new(&server.url, &server.key);
            Done::SignIn(client.signin().map(|v| (v, None)))
        });
    }

    pub(super) fn save_signin(&mut self, key: String, value: serde_json::Value) {
        let Some(server) = self.server() else { return };
        let label = signin::label(&key).to_owned();
        self.in_background(move || {
            let client = ServerClient::new(&server.url, &server.key);
            let mut changes = serde_json::Map::new();
            changes.insert(key, value);
            Done::SignIn(client.save_signin(&changes).map(|v| (v, Some(format!("Saved {label}")))))
        });
    }

    pub(super) fn test_signin(&mut self, mode: String) {
        let Some(server) = self.server() else { return };
        self.in_background(move || {
            let client = ServerClient::new(&server.url, &server.key);
            let outcome = client.test_signin(&mode);
            let note = match &outcome {
                Ok(v) if mode == "oidc" => {
                    if v.get("ok").and_then(serde_json::Value::as_bool) == Some(true) {
                        let keys = v.get("keys").and_then(serde_json::Value::as_u64).unwrap_or(0);
                        format!("OIDC OK ({keys} keys)")
                    } else {
                        let err =
                            v.get("error").and_then(serde_json::Value::as_str).unwrap_or("failed");
                        format!("OIDC failed: {err}")
                    }
                }
                Ok(v) => {
                    let st = v
                        .pointer("/result/state")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("unknown");
                    let detail = v
                        .pointer("/result/detail")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("");
                    if detail.is_empty() {
                        format!("Proxy check: {st}")
                    } else {
                        format!("Proxy check: {st} ({detail})")
                    }
                }
                Err(e) => format!("Test failed: {e}"),
            };
            Done::SignIn(client.signin().map(|v| (v, Some(note))))
        });
    }

    pub(super) fn patch_profile_login(
        &mut self,
        id: String,
        patch: crate::server_client::ProfilePatch,
        done: &'static str,
    ) {
        let Some(server) = self.server() else { return };
        self.in_background(move || {
            let client = ServerClient::new(&server.url, &server.key);
            match client.patch_profile(&id, &patch) {
                Ok(_) => Done::SignIn(client.signin().map(|v| (v, Some(done.into())))),
                Err(e) => Done::Told(format!("The server did not do that: {e}")),
            }
        });
    }

    fn signin_came(&mut self, result: Result<(SignInView, Option<String>), String>) {
        match result {
            Ok((view, note)) => self.set_server_signin(view, note),
            Err(e) => {
                if let Some(setup) = &mut self.setup {
                    setup.said = Some(format!("Sign-in status unavailable: {e}"));
                }
                self.changed = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streams_covers_gamecube_and_optical_disc_formats() {
        for name in [
            "Mario Kart - Double Dash!! (USA).rvz",
            "Metroid Prime (USA).RVZ",
            "Super Mario Sunshine (USA).wia",
            "F-Zero GX (USA).gcm",
            "Melee.ciso",
            "Wind Waker.gcz",
            "Disc.iso",
            "Disc.chd",
            "Disc.cue",
            "Dreamcast.gdi",
            "Dreamcast.cdi",
            "Multi.m3u",
            "Xbox.cci",
            "Xbox.xiso",
        ] {
            assert!(streams(name), "expected {name} to stream on demand");
        }
        for name in ["Disc.cue", "Dreamcast.gdi", "Multi.m3u"] {
            assert!(is_of_several_files(name), "expected {name} to be marked multi-file");
        }
        for name in ["Dreamcast.cdi", "Disc.chd", "Disc.iso"] {
            assert!(!is_of_several_files(name), "expected {name} to be single-file");
        }
        for name in ["Homebrew.dol", "Homebrew.elf", "Mario.nes", "Sonic.zip"] {
            assert!(!streams(name), "expected {name} not to stream");
        }
    }
}
