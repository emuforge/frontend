//! **Dynamic `forge-c` core catalog, registry, and Chromium-style auto-updater.**
//!
//! Desktop `emuforge` links zero emulator crates at compile time. Instead:
//! - [`CATALOG`] lists all 21 emuforge systems and their file extensions so ROM folder discovery
//!   works immediately before any core is downloaded.
//! - [`CoreRegistry`] loads installed `forge-c` shared libraries from `<data_dir>/cores/` (or
//!   from the APK's `nativeLibraryDir` on Android) and hot-swaps newly downloaded builds at
//!   runtime without restarting the app.
//! - [`CoreUpdater`] runs automatically on boot and whenever ROM collections are detected, reading
//!   `https://emuforge.org/hub/api/v1/manifest.json`, downloading Stable builds (falling back to
//!   Nightly when no Stable exists yet), verifying SHA-256 checksums, and keeping installed cores
//!   up to date. Post-download, players can switch any installed system between Stable and Nightly.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};

use forge_app::standalone::Waker;
#[cfg(not(target_family = "wasm"))]
use forge_c::host::Found;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Default hub manifest endpoint served by `emuforge.org`.
pub const DEFAULT_MANIFEST_URL: &str = "https://emuforge.org/hub/api/v1/manifest.json";

/// Release channel for an installed core.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    /// Versioned stable release (default whenever available).
    #[default]
    Stable,
    /// Latest development build from `main`.
    Nightly,
}

impl Channel {
    /// Short display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Stable => "Stable",
            Self::Nightly => "Nightly",
        }
    }

    /// Lowercase key stored in settings/manifests.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Nightly => "nightly",
        }
    }

    /// Parses `"stable"` or `"nightly"`.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "stable" => Some(Self::Stable),
            "nightly" => Some(Self::Nightly),
            _ => None,
        }
    }

    /// Flips between Stable and Nightly.
    #[must_use]
    pub const fn toggle(self) -> Self {
        match self {
            Self::Stable => Self::Nightly,
            Self::Nightly => Self::Stable,
        }
    }
}

/// Static catalog descriptor for one official emuforge system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogEntry {
    /// Canonical folder id (matches ES-DE / `places.rs` / `forge-c` `system_id`).
    pub folder: &'static str,
    /// Short tab / badge label.
    pub label: &'static str,
    /// Full console name.
    pub name: &'static str,
    /// Official emuforge emulator repository & core id (`"nesemu"`, `"xbemu"`, ...).
    pub emulator_id: &'static str,
    /// Supported game file extensions (lowercase, without dot) for immediate ROM scanning.
    pub extensions: &'static [&'static str],
    /// Whether the console has a built-in screen (handheld).
    pub own_screen: bool,
}

/// Looks up a catalog entry by its canonical folder id (`"nes"`, `"md"`, `"xbox"`, ...).
#[must_use]
pub fn by_folder(folder: &str) -> Option<&'static CatalogEntry> {
    CATALOG.iter().find(|e| e.folder == folder)
}

/// Looks up a catalog entry by its emulator id (`"nesemu"`, `"xbemu"`, ...).
#[must_use]
pub fn by_emulator(emulator_id: &str) -> Option<&'static CatalogEntry> {
    CATALOG.iter().find(|e| e.emulator_id == emulator_id)
}

/// Bundled fallback 256x256 PNG icon for an official emuforge emulator.
/// Used whenever its dynamic `forge-c` core is not loaded yet (first launch, offline, or dev APK).
#[must_use]
pub fn bundled_icon(emulator_id: &str) -> Option<&'static [u8]> {
    Some(match emulator_id {
        "nesemu" => include_bytes!("../assets/systems/nesemu.png"),
        "snesemu" => include_bytes!("../assets/systems/snesemu.png"),
        "mdemu" => include_bytes!("../assets/systems/mdemu.png"),
        "n64emu" => include_bytes!("../assets/systems/n64emu.png"),
        "xbemu" => include_bytes!("../assets/systems/xbemu.png"),
        "ps1emu" => include_bytes!("../assets/systems/ps1emu.png"),
        "ps2emu" => include_bytes!("../assets/systems/ps2emu.png"),
        "dcemu" => include_bytes!("../assets/systems/dcemu.png"),
        "gcemu" => include_bytes!("../assets/systems/gcemu.png"),
        "nx2emu" => include_bytes!("../assets/systems/nx2emu.png"),
        "gbemu" => include_bytes!("../assets/systems/gbemu.png"),
        "gbaemu" => include_bytes!("../assets/systems/gbaemu.png"),
        "dsemu" => include_bytes!("../assets/systems/dsemu.png"),
        "msemu" => include_bytes!("../assets/systems/msemu.png"),
        "sgemu" => include_bytes!("../assets/systems/sgemu.png"),
        "pcemu" => include_bytes!("../assets/systems/pcemu.png"),
        "ngemu" => include_bytes!("../assets/systems/ngemu.png"),
        "ngpemu" => include_bytes!("../assets/systems/ngpemu.png"),
        "wsemu" => include_bytes!("../assets/systems/wsemu.png"),
        "lynxemu" => include_bytes!("../assets/systems/lynxemu.png"),
        "at00emu" => include_bytes!("../assets/systems/at00emu.png"),
        "cvemu" => include_bytes!("../assets/systems/cvemu.png"),
        "ivemu" => include_bytes!("../assets/systems/ivemu.png"),
        "odemu" => include_bytes!("../assets/systems/odemu.png"),
        "vexemu" => include_bytes!("../assets/systems/vexemu.png"),
        "cabemu" => include_bytes!("../assets/systems/cabemu.png"),
        _ => return None,
    })
}

/// Whether an emulator has a build for browsers.
pub fn plays_in_browsers(id: &str) -> bool {
    !matches!(id, "xbemu" | "ps2emu" | "gcemu" | "nx2emu")
}

/// Complete catalog of all emuforge systems that this build has.
pub const CATALOG: &[CatalogEntry] = &[
    CatalogEntry {
        folder: "nes",
        label: "NES",
        name: "NES / Famicom",
        emulator_id: "nesemu",
        extensions: &["nes", "fds", "qd", "zip"],
        own_screen: false,
    },
    CatalogEntry {
        folder: "snes",
        label: "SNES",
        name: "Super Nintendo",
        emulator_id: "snesemu",
        extensions: &["sfc", "smc", "zip"],
        own_screen: false,
    },
    CatalogEntry {
        folder: "md",
        label: "Mega Drive",
        name: "Mega Drive, Mega CD & 32X",
        emulator_id: "mdemu",
        extensions: &["md", "gen", "smd", "bin", "32x", "cue", "chd", "m3u", "zip"],
        own_screen: false,
    },
    CatalogEntry {
        folder: "n64",
        label: "N64",
        name: "Nintendo 64",
        emulator_id: "n64emu",
        extensions: &["z64", "n64", "v64", "zip"],
        own_screen: false,
    },
    CatalogEntry {
        folder: "xbox",
        label: "Xbox",
        name: "Xbox",
        emulator_id: "xbemu",
        extensions: &["cci", "iso", "xiso", "xbe"],
        own_screen: false,
    },
    CatalogEntry {
        folder: "psx",
        label: "PlayStation",
        name: "PlayStation",
        emulator_id: "ps1emu",
        extensions: &["cue", "chd", "m3u", "exe", "zip"],
        own_screen: false,
    },
    CatalogEntry {
        folder: "ps2",
        label: "PlayStation 2",
        name: "PlayStation 2",
        emulator_id: "ps2emu",
        extensions: &["iso", "cue", "chd", "elf"],
        own_screen: false,
    },
    CatalogEntry {
        folder: "dc",
        label: "Dreamcast",
        name: "Sega Dreamcast",
        emulator_id: "dcemu",
        extensions: &["gdi", "cdi", "chd", "cue", "iso", "zip", "elf", "bin"],
        own_screen: false,
    },
    CatalogEntry {
        folder: "gc",
        label: "GameCube",
        name: "Nintendo GameCube",
        emulator_id: "gcemu",
        extensions: &["rvz", "wia", "iso", "gcm", "ciso", "gcz", "dol", "elf"],
        own_screen: false,
    },
    CatalogEntry {
        folder: "gb",
        label: "Game Boy",
        name: "Game Boy & Game Boy Color",
        emulator_id: "gbemu",
        extensions: &["gb", "gbc", "sgb", "zip"],
        own_screen: true,
    },
    CatalogEntry {
        folder: "gba",
        label: "GBA",
        name: "Game Boy Advance",
        emulator_id: "gbaemu",
        extensions: &["gba", "zip"],
        own_screen: true,
    },
    CatalogEntry {
        folder: "nds",
        label: "Nintendo DS",
        name: "Nintendo DS",
        emulator_id: "dsemu",
        extensions: &["nds", "zip"],
        own_screen: true,
    },
    CatalogEntry {
        folder: "sms",
        label: "Master System",
        name: "Master System & Game Gear",
        emulator_id: "msemu",
        extensions: &["sms", "gg", "zip"],
        own_screen: false,
    },
    CatalogEntry {
        folder: "sg1000",
        label: "SG-1000",
        name: "SG-1000 & SC-3000",
        emulator_id: "sgemu",
        extensions: &["sg", "sc", "zip"],
        own_screen: false,
    },
    CatalogEntry {
        folder: "pcengine",
        label: "PC Engine",
        name: "PC Engine / TurboGrafx-16",
        emulator_id: "pcemu",
        extensions: &["pce", "sgx", "cue", "chd", "m3u", "zip"],
        own_screen: false,
    },
    CatalogEntry {
        folder: "neogeo",
        label: "Neo Geo",
        name: "Neo Geo AES / MVS / CD",
        emulator_id: "ngemu",
        extensions: &["neo", "cue", "chd", "zip"],
        own_screen: false,
    },
    CatalogEntry {
        folder: "ngp",
        label: "Neo Geo Pocket",
        name: "Neo Geo Pocket & Color",
        emulator_id: "ngpemu",
        extensions: &["ngp", "ngc", "npc", "zip"],
        own_screen: true,
    },
    CatalogEntry {
        folder: "wonderswan",
        label: "WonderSwan",
        name: "WonderSwan & Color",
        emulator_id: "wsemu",
        extensions: &["ws", "wsc", "zip"],
        own_screen: true,
    },
    CatalogEntry {
        folder: "lynx",
        label: "Atari Lynx",
        name: "Atari Lynx",
        emulator_id: "lynxemu",
        extensions: &["lnx", "lyx", "o", "zip"],
        own_screen: true,
    },
    CatalogEntry {
        folder: "atari2600",
        label: "Atari",
        name: "Atari 2600 / 5200 / 7800",
        emulator_id: "at00emu",
        extensions: &["a26", "a52", "a78", "bin", "rom", "zip"],
        own_screen: false,
    },
    CatalogEntry {
        folder: "colecovision",
        label: "ColecoVision",
        name: "ColecoVision",
        emulator_id: "cvemu",
        extensions: &["col", "rom", "bin", "zip"],
        own_screen: false,
    },
    CatalogEntry {
        folder: "intellivision",
        label: "Intellivision",
        name: "Intellivision",
        emulator_id: "ivemu",
        extensions: &["int", "bin", "rom", "zip"],
        own_screen: false,
    },
    CatalogEntry {
        folder: "odyssey2",
        label: "Odyssey 2",
        name: "Odyssey 2 / Videopac",
        emulator_id: "odemu",
        extensions: &["bin", "rom", "zip"],
        own_screen: false,
    },
    CatalogEntry {
        folder: "vectrex",
        label: "Vectrex",
        name: "Vectrex",
        emulator_id: "vexemu",
        extensions: &["vec", "bin", "gam", "zip"],
        own_screen: true,
    },
    CatalogEntry {
        folder: "arcade",
        label: "Arcade",
        name: "Arcade",
        emulator_id: "cabemu",
        extensions: &["zip"],
        own_screen: false,
    },
    CatalogEntry {
        folder: "nx2",
        label: "Switch 2",
        name: "Nintendo Switch 2",
        emulator_id: "nx2emu",
        extensions: &["nx", "nup"],
        own_screen: true,
    },
];

/// Looks up a catalog entry by canonical system folder id.
#[must_use]
pub fn catalog_by_folder(folder: &str) -> Option<&'static CatalogEntry> {
    CATALOG.iter().find(|e| e.folder == folder)
}

/// Looks up a catalog entry by official emulator id (`"nesemu"`, `"xbemu"`, ...).
#[must_use]
pub fn catalog_by_emulator(emulator_id: &str) -> Option<&'static CatalogEntry> {
    CATALOG.iter().find(|e| e.emulator_id == emulator_id)
}

/// Metadata written alongside an installed dynamic core (`<data_dir>/cores/<id>/installed.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledMeta {
    /// Emulator id (`"nesemu"`).
    pub emulator: String,
    /// Active release channel (`stable` or `nightly`).
    pub channel: Channel,
    /// Installed release tag or commit (`"0.0.1"`, `"abc1234"`).
    pub tag: String,
    /// Release date (`YYYY-MM-DD`).
    pub date: String,
    /// Lowercase SHA-256 hex of the downloaded archive, if verified.
    #[serde(default)]
    pub sha256: Option<String>,
    /// Extracted shared library filename inside `<data_dir>/cores/<id>/`.
    pub library: String,
}

/// Live runtime state of one official emulator core (installed vs downloading vs up to date).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CoreState {
    /// Installed metadata, if present on disk.
    pub installed: Option<InstalledMeta>,
    /// Latest available stable tag from the hub manifest, if any.
    pub latest_stable: Option<String>,
    /// Latest available nightly tag from the hub manifest, if any.
    pub latest_nightly: Option<String>,
    /// Whether the installed build matches the latest tag on its active channel.
    pub up_to_date: bool,
    /// Whether this core is currently downloading / updating.
    pub updating: bool,
    /// Last error message for this core, if an update failed.
    pub error: Option<String>,
}

/// Overall Chromium-style update status shown in the UI header & Settings -> Cores.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdatePhase {
    /// No update check has run yet.
    #[default]
    Idle,
    /// Checking `emuforge.org/hub/api/v1/manifest.json`.
    Checking,
    /// Downloading and installing cores for detected systems.
    Updating {
        /// Core currently being downloaded.
        current: String,
        /// Number of cores completed so far in this pass.
        done: usize,
        /// Total cores queued in this pass.
        total: usize,
    },
    /// Every needed core is installed and current (green checkmark).
    UpToDate {
        /// Count of installed & verified cores.
        count: usize,
    },
    /// One or more needed cores failed to download/load or have no compatible build yet.
    NeedsAttention {
        /// Count of installed & verified cores.
        installed: usize,
        /// Count of needed cores that failed or are unavailable.
        issues: usize,
    },
    /// Offline or manifest unreachable; already-installed cores continue working.
    Offline(String),
}

/// Snapshot of the updater's overall status and per-emulator states.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateSnapshot {
    /// Overall phase.
    pub phase: UpdatePhase,
    /// Per-emulator state keyed by `emulator_id`.
    pub cores: HashMap<String, CoreState>,
}

/// Summary of a synchronous on-disk core scan (`<data_dir>/cores/` + `EMUFORGE_CORES_DIR`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiskCoreScan {
    /// Total cores currently available on disk after reconciliation.
    pub total: usize,
    /// Number of cores sourced from `EMUFORGE_CORES_DIR` (developer own builds).
    pub own_count: usize,
    /// Emulator IDs newly discovered on disk.
    pub added: Vec<String>,
    /// Emulator IDs whose on-disk library changed (path, size, mtime, or version).
    pub updated: Vec<String>,
    /// Emulator IDs removed because their files are no longer on disk.
    pub removed: Vec<String>,
}

impl DiskCoreScan {
    /// Returns `true` when any core was added, replaced/updated, or removed on disk.
    #[must_use]
    pub fn changed(&self) -> bool {
        !self.added.is_empty() || !self.updated.is_empty() || !self.removed.is_empty()
    }

    /// Formats a localized user-facing summary of the disk scan result.
    #[must_use]
    pub fn format_feedback(&self) -> String {
        format_disk_refresh_feedback(
            self.total,
            self.added.len(),
            self.updated.len(),
            self.removed.len(),
        )
    }
}

/// Formats localized user-facing feedback for a disk core refresh (native or server).
#[must_use]
pub fn format_disk_refresh_feedback(
    total: usize,
    added: usize,
    updated: usize,
    removed: usize,
) -> String {
    let mut parts = Vec::new();
    if added > 0 {
        parts
            .push(crate::i18n::tf("settings.cores.change_added", &[("count", &added.to_string())]));
    }
    if updated > 0 {
        parts.push(crate::i18n::tf(
            "settings.cores.change_updated",
            &[("count", &updated.to_string())],
        ));
    }
    if removed > 0 {
        parts.push(crate::i18n::tf(
            "settings.cores.change_removed",
            &[("count", &removed.to_string())],
        ));
    }
    if parts.is_empty() {
        crate::i18n::tf("settings.cores.refreshed_no_changes", &[("count", &total.to_string())])
    } else {
        crate::i18n::tf(
            "settings.cores.refreshed_changes",
            &[("count", &total.to_string()), ("changes", &parts.join(", "))],
        )
    }
}

// --- Process-wide dynamic `forge-c` core registry ---

#[cfg(not(target_family = "wasm"))]
static REGISTRY: OnceLock<RwLock<HashMap<String, &'static Found>>> = OnceLock::new();
#[cfg(not(target_family = "wasm"))]
type ProbeCache = HashMap<PathBuf, (u64, u128, &'static Found)>;
#[cfg(not(target_family = "wasm"))]
static PROBE_CACHE: OnceLock<RwLock<ProbeCache>> = OnceLock::new();
#[cfg(not(target_family = "wasm"))]
type StampMap = HashMap<String, (PathBuf, u64, u128)>;
#[cfg(not(target_family = "wasm"))]
static LOADED_STAMPS: OnceLock<RwLock<StampMap>> = OnceLock::new();
#[cfg(target_family = "wasm")]
static WASM_CORES: RwLock<Vec<&'static Found>> = RwLock::new(Vec::new());
static REGISTRY_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static CORE_STATUS: OnceLock<RwLock<HashMap<String, String>>> = OnceLock::new();
static CORE_DOWNLOADING: OnceLock<RwLock<std::collections::HashSet<String>>> = OnceLock::new();

#[cfg(not(target_family = "wasm"))]
fn registry() -> &'static RwLock<HashMap<String, &'static Found>> {
    REGISTRY.get_or_init(|| RwLock::new(HashMap::new()))
}

#[cfg(target_family = "wasm")]
/// **A core that the server has for browsers**: what it says of itself, and which release it is.
pub struct Found {
    /// The emulator's id.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Its release's tag, or nothing for a build of the admin's own.
    pub tag: String,
    /// The channel that it is of, or nothing for such a build.
    pub channel: Option<Channel>,
    /// The channel that is wanted, or such a build. It may be still to come.
    pub wanted: Option<Channel>,
    /// Whether there is such a build.
    pub own: bool,
    /// The releases that there are.
    pub stable: Option<String>,
    /// See `stable`.
    pub nightly: Option<String>,
    /// Whether this entry only describes a server-side native streaming core (no browser `.wasm`).
    pub native_only: bool,
    emulator: Option<&'static forge_app::standalone::Emulator>,
    /// What was told of it.
    told: serde_json::Value,
}

#[cfg(target_family = "wasm")]
impl Found {
    /// Whether a real browser `.wasm` core is loaded and ready to run (false for `"coming"`
    /// placeholders and server-only streaming cores that have no browser `.wasm` build).
    #[must_use]
    pub fn is_playable(&self) -> bool {
        self.emulator.is_some() && !self.native_only
    }

    /// What can be chosen: a build of the admin's own (nothing), and the channels that have one.
    #[must_use]
    pub fn choices(&self) -> Vec<Option<Channel>> {
        let all = [
            (self.own, None),
            (self.stable.is_some(), Some(Channel::Stable)),
            (self.nightly.is_some(), Some(Channel::Nightly)),
        ];
        all.into_iter().filter_map(|(is, choice)| is.then_some(choice)).collect()
    }

    /// What the core is, as its settings and controls need it. It does not run here.
    ///
    /// # Errors
    /// It did not say what it is.
    pub fn core(&self) -> Result<forge_app::standalone::Core, String> {
        let emulator = self.emulator.ok_or("this core does not say what it is")?;
        Ok(forge_app::standalone::Core { emulator, opens: forge_app::standalone::Opens::Files })
    }
}

/// Takes what the server says of its cores (`GET /api/cores`). One that is still coming is only an id.
#[cfg(target_family = "wasm")]
pub fn set_server_cores(cores: &[serde_json::Value]) {
    let text = |core: &serde_json::Value, name: &str| core[name].as_str().map(str::to_owned);
    let mut known = WASM_CORES.write().unwrap_or_else(PoisonError::into_inner);
    let all = cores.iter().filter_map(|core| {
        // The list comes often, and what is made of it is kept for good: only another one is new.
        if let Some(same) = known.iter().find(|old| old.told == *core) {
            return Some(*same);
        }
        let name = text(core, "id")?;
        let hello = &core["hello"];
        let found = Found {
            version: text(&hello["emulator"], "version").unwrap_or_default(),
            tag: text(core, "tag").unwrap_or_default(),
            channel: text(core, "channel").and_then(|c| Channel::parse(&c)),
            wanted: text(core, "wanted").and_then(|c| Channel::parse(&c)),
            own: core["own"] == true,
            stable: text(core, "stable"),
            nightly: text(core, "nightly"),
            native_only: core["native_only"] == true,
            emulator: forge_app::mirror::emulator(hello).ok(),
            told: core.clone(),
            name,
        };
        Some(&*Box::leak(Box::new(found)))
    });
    let all: Vec<&'static Found> = all.collect();
    *known = all;
    REGISTRY_GEN.fetch_add(1, std::sync::atomic::Ordering::Release);
}

/// The server's core for browsers of this emulator, if there is one.
#[cfg(target_family = "wasm")]
#[must_use]
pub fn loaded(emulator_id: &str) -> Option<&'static Found> {
    let known = WASM_CORES.read().unwrap_or_else(PoisonError::into_inner);
    known.iter().find(|core| core.name == emulator_id).copied()
}

/// Stub `CoreUpdater` on WebAssembly (core availability comes from `emuserver`).
#[cfg(target_family = "wasm")]
pub struct CoreUpdater;

#[cfg(target_family = "wasm")]
impl CoreUpdater {
    /// Creates a no-op updater for the browser frontend.
    #[must_use]
    pub fn new(_data_dir: PathBuf) -> Self {
        Self
    }

    /// Monotonic update version counter (always zero on WebAssembly).
    #[must_use]
    pub fn version(&self) -> u64 {
        0
    }

    /// Registers a wake callback (no-op on WebAssembly).
    pub fn set_waker(&self, _waker: Waker) {}

    /// Returns a snapshot reflecting the `.wasm` cores served by `emuserver`.
    #[must_use]
    pub fn snapshot(&self) -> UpdateSnapshot {
        let known = WASM_CORES.read().unwrap_or_else(PoisonError::into_inner);
        let cores = known.iter().map(|core| {
            let state = CoreState {
                installed: Some(InstalledMeta {
                    emulator: core.name.clone(),
                    channel: core.channel.unwrap_or_default(),
                    tag: if core.tag.is_empty() { core.version.clone() } else { core.tag.clone() },
                    date: String::new(),
                    sha256: None,
                    library: format!("{}.wasm", core.name),
                }),
                latest_stable: core.stable.clone(),
                latest_nightly: core.nightly.clone(),
                up_to_date: true,
                // The other channel's comes.
                updating: core.channel != core.wanted && core.choices().contains(&core.wanted),
                ..CoreState::default()
            };
            (core.name.clone(), state)
        });
        let cores = cores.collect();
        UpdateSnapshot { phase: UpdatePhase::Idle, cores }
    }

    /// No-op on WebAssembly (server handles disk refresh via `server_refresh_cores`).
    #[must_use]
    pub fn refresh_from_disk(&self) -> DiskCoreScan {
        DiskCoreScan { total: loaded_count(), ..DiskCoreScan::default() }
    }

    /// No-op on WebAssembly.
    pub fn sync_async(&self, _targets: Vec<String>, _channels: HashMap<String, Channel>) {}

    /// No-op on WebAssembly.
    pub fn switch_channel_async(&self, _emulator_id: String, _channel: Channel) {}
}

fn core_status_map() -> &'static RwLock<HashMap<String, String>> {
    CORE_STATUS.get_or_init(|| RwLock::new(HashMap::new()))
}

fn core_downloading_set() -> &'static RwLock<std::collections::HashSet<String>> {
    CORE_DOWNLOADING.get_or_init(|| RwLock::new(std::collections::HashSet::new()))
}

/// Human-readable reason why `emulator_id` is not currently loaded (downloading, error, or not installed).
#[must_use]
pub fn unavailable_reason(emulator_id: &str) -> String {
    if core_downloading_set().read().unwrap_or_else(PoisonError::into_inner).contains(emulator_id) {
        return format!("{emulator_id} is downloading now. Try again in a moment.");
    }
    if let Some(err) =
        core_status_map().read().unwrap_or_else(PoisonError::into_inner).get(emulator_id)
    {
        return format!(
            "{emulator_id} is not available: {err}. Open Settings -> Cores for details."
        );
    }
    format!("{emulator_id} is not installed yet. Open Settings -> Cores to check status.")
}

/// Returns the loaded `forge-c` core for `emulator_id`, if installed and probed.
#[cfg(not(target_family = "wasm"))]
#[must_use]
pub fn loaded(emulator_id: &str) -> Option<&'static Found> {
    registry().read().unwrap_or_else(PoisonError::into_inner).get(emulator_id).copied()
}

/// **The channels that an emulator's core can be taken from**, and the place of the one that is:
/// the player's choice, or the server's in a page, where a build of the admin's own is one too
/// (nothing). Where there is no other, there is nothing to choose.
#[must_use]
pub fn choices(
    settings: &crate::settings::Settings,
    emulator_id: &str,
) -> Option<(Vec<Option<Channel>>, usize)> {
    let core = loaded(emulator_id)?;
    #[cfg(not(target_family = "wasm"))]
    let (all, is) = {
        let _ = core;
        (
            vec![Some(Channel::Stable), Some(Channel::Nightly)],
            Some(settings.channel_for(emulator_id)),
        )
    };
    #[cfg(target_family = "wasm")]
    let (all, is) = {
        let _ = settings;
        (core.choices(), core.wanted)
    };
    let at = all.iter().position(|one| *one == is).unwrap_or(0);
    (all.len() > 1).then_some((all, at))
}

/// The channel that comes after it in the switch.
#[must_use]
pub fn next_choice(
    settings: &crate::settings::Settings,
    emulator_id: &str,
) -> Option<Option<Channel>> {
    let (all, at) = choices(settings, emulator_id)?;
    Some(all[(at + 1) % all.len()])
}

/// What a choice is called.
#[must_use]
pub const fn choice_label(choice: Option<Channel>) -> &'static str {
    match choice {
        Some(channel) => channel.label(),
        None => "Own Build",
    }
}

/// Count of currently loaded `forge-c` cores (O(1), zero allocation).
#[must_use]
pub fn loaded_count() -> usize {
    #[cfg(not(target_family = "wasm"))]
    {
        registry().read().unwrap_or_else(PoisonError::into_inner).len()
    }
    #[cfg(target_family = "wasm")]
    {
        WASM_CORES.read().unwrap_or_else(PoisonError::into_inner).len()
    }
}

/// Monotonic counter bumped whenever any core is loaded or hot-swapped (e.g. live release-channel
/// switch), allowing the UI to refresh icons, controller specs, and core summaries immediately.
#[must_use]
pub fn loaded_generation() -> u64 {
    REGISTRY_GEN.load(std::sync::atomic::Ordering::Acquire)
}

/// Lists all currently loaded `forge-c` cores.
#[cfg(not(target_family = "wasm"))]
#[must_use]
pub fn all_loaded() -> Vec<&'static Found> {
    let guard = registry().read().unwrap_or_else(PoisonError::into_inner);
    let mut out: Vec<&'static Found> = guard.values().copied().collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Registers (or hot-swaps) a probed `forge-c` core into the global registry.
#[cfg(not(target_family = "wasm"))]
pub fn register(found: Found) -> &'static Found {
    let name = found.name.clone();
    let path = found.library.clone();
    let stamp = file_stamp(&path);
    let leaked: &'static Found = Box::leak(Box::new(found));
    if let Some((len, mtime)) = stamp {
        PROBE_CACHE
            .get_or_init(|| RwLock::new(HashMap::new()))
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(path.clone(), (len, mtime, leaked));
        LOADED_STAMPS
            .get_or_init(|| RwLock::new(HashMap::new()))
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(name.clone(), (path, len, mtime));
    }
    registry().write().unwrap_or_else(PoisonError::into_inner).insert(name, leaked);
    REGISTRY_GEN.fetch_add(1, std::sync::atomic::Ordering::Release);
    leaked
}

#[cfg(not(target_family = "wasm"))]
fn file_stamp(path: &Path) -> Option<(u64, u128)> {
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis());
    Some((meta.len(), mtime))
}

#[cfg(not(target_family = "wasm"))]
fn collect_library_candidates(dir: &Path) -> Vec<PathBuf> {
    let ext = std::env::consts::DLL_EXTENSION;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut candidates = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
            candidates.push(p);
        } else if p.is_dir() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("framework")) {
            if let Some(stem) = p.file_stem() {
                let bin = p.join(stem);
                if bin.is_file() {
                    candidates.push(bin);
                }
            }
        } else if p.is_dir()
            && let Ok(sub) = std::fs::read_dir(&p)
        {
            for sub_entry in sub.flatten() {
                let sp = sub_entry.path();
                if sp.is_file() && sp.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
                    candidates.push(sp);
                }
            }
        }
    }
    candidates.sort();
    candidates
}

#[cfg(not(target_family = "wasm"))]
fn probe_cached(path: &Path) -> Option<(&'static Found, u64, u128)> {
    let (len, mtime) = file_stamp(path)?;
    let cache = PROBE_CACHE.get_or_init(|| RwLock::new(HashMap::new()));
    if let Some(&(c_len, c_mtime, found)) =
        cache.read().unwrap_or_else(PoisonError::into_inner).get(path)
        && c_len == len
        && c_mtime == mtime
    {
        return Some((found, len, mtime));
    }
    let found = Found::probe(path).ok()?;
    let leaked: &'static Found = Box::leak(Box::new(found));
    cache
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(path.to_path_buf(), (len, mtime, leaked));
    Some((leaked, len, mtime))
}

/// The emulators whose cores are a developer's own (`EMUFORGE_CORES_DIR`). No update replaces them.
#[cfg(not(target_family = "wasm"))]
static OWN_CORES: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// Folder where dynamic cores live inside `data_dir`.
#[must_use]
pub fn cores_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("cores")
}

/// Loads all already-installed `forge-c` cores from `<data_dir>/cores/` (and optional extra
/// directories such as a local dev build dir or Android's `nativeLibraryDir`).
#[cfg(not(target_family = "wasm"))]
pub fn load_installed(data_dir: &Path) -> usize {
    reload_from_disk(data_dir).total
}

/// Reconciles the process-wide core registry with what is currently on disk in
/// `<data_dir>/cores/`, `EMUFORGE_CORES_DIR`, and any bundled platform directories.
///
/// Unchanged libraries are reused from the stat cache without re-probing; deleted files are
/// evicted immediately and newly added or replaced libraries are probed and registered.
#[cfg(not(target_family = "wasm"))]
pub fn reload_from_disk(data_dir: &Path) -> DiskCoreScan {
    let prev_reg: HashMap<String, &'static Found> =
        registry().read().unwrap_or_else(PoisonError::into_inner).clone();
    let prev_stamps: StampMap = LOADED_STAMPS
        .get_or_init(|| RwLock::new(HashMap::new()))
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();

    let mut next_reg: HashMap<String, &'static Found> = HashMap::new();
    let mut next_stamps: StampMap = HashMap::new();
    let mut next_own: Vec<String> = Vec::new();

    // Standard downloaded cores in `<data_dir>/cores/`.
    let dir = cores_dir(data_dir);
    for path in collect_library_candidates(&dir) {
        if let Some((found, len, mtime)) = probe_cached(&path) {
            next_stamps.insert(found.name.clone(), (path, len, mtime));
            next_reg.insert(found.name.clone(), found);
        }
    }
    // Prefer the exact library referenced by `installed.json` when multiple versions sit in a dir.
    for entry in CATALOG {
        if let Some(meta) = read_installed_meta(data_dir, entry.emulator_id) {
            let preferred = dir.join(entry.emulator_id).join(&meta.library);
            if let Some((found, len, mtime)) = probe_cached(&preferred) {
                next_stamps.insert(found.name.clone(), (preferred, len, mtime));
                next_reg.insert(found.name.clone(), found);
            }
        }
    }

    // Optional developer override directory (`EMUFORGE_CORES_DIR`) for local core testing.
    if let Ok(extra) = std::env::var("EMUFORGE_CORES_DIR") {
        for part in std::env::split_paths(&extra) {
            for path in collect_library_candidates(&part) {
                if let Some((found, len, mtime)) = probe_cached(&path) {
                    if !next_own.contains(&found.name) {
                        next_own.push(found.name.clone());
                    }
                    next_stamps.insert(found.name.clone(), (path, len, mtime));
                    next_reg.insert(found.name.clone(), found);
                }
            }
        }
    }
    #[cfg(target_os = "android")]
    {
        // On Android, pre-built arm64-v8a cores are bundled directly in the APK's nativeLibraryDir.
        for entry in CATALOG {
            if next_reg.contains_key(entry.emulator_id) {
                continue;
            }
            if let Some(&existing) = prev_reg.get(entry.emulator_id) {
                next_reg.insert(existing.name.clone(), existing);
                continue;
            }
            for candidate in [
                format!("lib{}_libretro_android.so", entry.emulator_id),
                format!("lib{}_core.so", entry.emulator_id),
            ] {
                match Found::probe(Path::new(&candidate)) {
                    Ok(found) => {
                        log::info!(target: "core", "loaded bundled Android core {}", found.name);
                        let name = found.name.clone();
                        let leaked: &'static Found = Box::leak(Box::new(found));
                        next_reg.insert(name, leaked);
                        break;
                    }
                    Err(err) if candidate.ends_with("_core.so") => {
                        log::warn!(
                            target: "core",
                            "failed to probe bundled Android core {candidate}: {err}"
                        );
                    }
                    Err(_) => {}
                }
            }
        }
    }
    #[cfg(target_os = "ios")]
    {
        // On iOS, pre-built arm64 forge-c cores are bundled inside `App.app/Frameworks/` as
        // signed `.framework` bundles (or `.dylib`s) so they pass Apple code-signature checks.
        if let Ok(exe) = std::env::current_exe()
            && let Some(frameworks) = exe.parent().map(|dir| dir.join("Frameworks"))
        {
            for path in collect_library_candidates(&frameworks) {
                if let Some((found, len, mtime)) = probe_cached(&path) {
                    next_stamps.insert(found.name.clone(), (path, len, mtime));
                    next_reg.insert(found.name.clone(), found);
                }
            }
        }
    }

    let mut added = Vec::new();
    let mut updated = Vec::new();
    let mut removed = Vec::new();
    for (id, found) in &next_reg {
        match prev_reg.get(id) {
            None => added.push(id.clone()),
            Some(old) => {
                let stamp_changed = prev_stamps.get(id) != next_stamps.get(id);
                if stamp_changed || old.version != found.version || old.library != found.library {
                    updated.push(id.clone());
                }
            }
        }
    }
    for id in prev_reg.keys() {
        if !next_reg.contains_key(id) {
            removed.push(id.clone());
        }
    }
    added.sort();
    updated.sort();
    removed.sort();
    next_own.sort();

    let total = next_reg.len();
    let own_count = next_own.len();
    {
        let mut status = core_status_map().write().unwrap_or_else(PoisonError::into_inner);
        for id in next_reg.keys() {
            status.remove(id);
        }
    }
    *registry().write().unwrap_or_else(PoisonError::into_inner) = next_reg;
    *LOADED_STAMPS
        .get_or_init(|| RwLock::new(HashMap::new()))
        .write()
        .unwrap_or_else(PoisonError::into_inner) = next_stamps;
    *OWN_CORES.write().unwrap_or_else(PoisonError::into_inner) = next_own;

    let scan = DiskCoreScan { total, own_count, added, updated, removed };
    if scan.changed() {
        REGISTRY_GEN.fetch_add(1, std::sync::atomic::Ordering::Release);
    }
    scan
}

/// Reads `installed.json` for `emulator_id` if present on disk and its library file still exists.
#[must_use]
pub fn read_installed_meta(data_dir: &Path, emulator_id: &str) -> Option<InstalledMeta> {
    let dir = cores_dir(data_dir).join(emulator_id);
    let path = dir.join("installed.json");
    let text = std::fs::read_to_string(path).ok()?;
    let meta: InstalledMeta = serde_json::from_str(&text).ok()?;
    if meta.library.is_empty() || !dir.join(&meta.library).is_file() {
        return None;
    }
    Some(meta)
}

// --- Hub manifest schema ---

/// Top-level hub release manifest (`https://emuforge.org/hub/api/v1/manifest.json`).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Manifest {
    /// Schema version (currently `1`).
    #[serde(default)]
    pub schema: u32,
    /// UTC timestamp when the hub generated the manifest.
    #[serde(default)]
    pub generated: String,
    /// All emulators published on emuforge.
    #[serde(default)]
    pub emulators: Vec<ManifestEmulator>,
}

/// One emulator entry inside [`Manifest`].
#[derive(Clone, Debug, Deserialize)]
pub struct ManifestEmulator {
    /// Emulator id (`"nesemu"`).
    pub id: String,
    /// System slug.
    #[serde(default)]
    pub system: String,
    /// Channels (`stable`, `nightly`).
    #[serde(default)]
    pub channels: ManifestChannels,
}

/// Stable and Nightly channels of one emulator.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ManifestChannels {
    /// Latest versioned release, or `None`.
    pub stable: Option<ManifestRelease>,
    /// Latest passing development pre-release, or `None`.
    pub nightly: Option<ManifestRelease>,
}

/// One release channel snapshot.
#[derive(Clone, Debug, Deserialize)]
pub struct ManifestRelease {
    /// Release tag (`"0.0.1"` or 7-char commit).
    pub tag: String,
    /// Release date (`YYYY-MM-DD`).
    #[serde(default)]
    pub date: String,
    /// Downloadable assets.
    #[serde(default)]
    pub assets: Vec<ManifestAsset>,
}

/// One downloadable file in a release.
#[derive(Clone, Debug, Deserialize)]
pub struct ManifestAsset {
    /// Filename.
    pub file: String,
    /// HTTPS download URL.
    pub url: String,
    /// Asset kind (`"core"`, `"standalone"`, `"wasm"`, `"frontend"`).
    #[serde(default)]
    pub kind: String,
    /// Supported capabilities (`"emuforge-c"`, `"libretro"`, ...).
    #[serde(default)]
    pub capabilities: Vec<String>,
    /// Platform key (`"linux-x86_64"`, `"macos-universal"`, `"windows-x86_64"`, ...).
    #[serde(default)]
    pub platform: String,
    /// Lowercase SHA-256 hex digest, when available.
    #[serde(default)]
    pub sha256: Option<String>,
}

/// Platform preference list for the current host OS, CPU architecture, and C library.
#[must_use]
pub fn current_platforms() -> &'static [&'static str] {
    #[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "musl"))]
    {
        &["linux-x86_64-musl"]
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64", not(target_env = "musl")))]
    {
        &["linux-x86_64"]
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64", target_env = "musl"))]
    {
        &["linux-arm64-musl"]
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64", not(target_env = "musl")))]
    {
        &["linux-arm64"]
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        &["macos-arm64", "macos-universal"]
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        &["macos-x86_64", "macos-universal"]
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        &["windows-x86_64"]
    }
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    {
        &["windows-arm64", "windows-x86_64"]
    }
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    {
        &["android-arm64"]
    }
    #[cfg(all(target_os = "android", target_arch = "x86_64"))]
    {
        &["android-x86_64"]
    }
    #[cfg(all(target_os = "ios", target_arch = "aarch64"))]
    {
        &["ios-arm64"]
    }
    #[cfg(not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "aarch64"),
        all(target_os = "android", target_arch = "aarch64"),
        all(target_os = "android", target_arch = "x86_64"),
        all(target_os = "ios", target_arch = "aarch64"),
    )))]
    {
        &[]
    }
}

/// Picks the best `forge-c` core asset for `platforms` from `release`.
#[must_use]
pub fn pick_core_asset<'a>(
    release: &'a ManifestRelease,
    platforms: &[&str],
) -> Option<&'a ManifestAsset> {
    for &plat in platforms {
        if let Some(asset) = release.assets.iter().find(|a| {
            a.platform == plat
                && a.kind == "core"
                && a.capabilities.iter().any(|c| c == "emuforge-c")
        }) {
            return Some(asset);
        }
    }
    None
}

/// Chooses the effective channel and release for an emulator:
/// - Honors `preferred` (Stable by default).
/// - Falls back from Stable to Nightly automatically when no Stable release exists yet.
#[must_use]
pub fn resolve_channel<'a>(
    channels: &'a ManifestChannels,
    preferred: Channel,
    platforms: &[&str],
) -> Option<(Channel, &'a ManifestRelease, &'a ManifestAsset)> {
    let try_ch = |ch: Channel| -> Option<(Channel, &'a ManifestRelease, &'a ManifestAsset)> {
        let rel = match ch {
            Channel::Stable => channels.stable.as_ref()?,
            Channel::Nightly => channels.nightly.as_ref()?,
        };
        let asset = pick_core_asset(rel, platforms)?;
        Some((ch, rel, asset))
    };
    match preferred {
        Channel::Stable => try_ch(Channel::Stable).or_else(|| try_ch(Channel::Nightly)),
        Channel::Nightly => try_ch(Channel::Nightly).or_else(|| try_ch(Channel::Stable)),
    }
}

/// Background worker implementing Chromium-style automatic core downloads and updates.
#[cfg(not(target_family = "wasm"))]
pub struct CoreUpdater {
    #[cfg_attr(any(target_os = "android", target_os = "ios"), allow(dead_code))]
    data_dir: PathBuf,
    state: Arc<Mutex<UpdateSnapshot>>,
    version: Arc<std::sync::atomic::AtomicU64>,
    waker: Arc<Mutex<Option<Waker>>>,
    #[cfg_attr(any(target_os = "android", target_os = "ios"), allow(dead_code))]
    manifest_url: String,
}

#[cfg(not(target_family = "wasm"))]
impl CoreUpdater {
    /// Creates an updater for `data_dir` and seeds initial state from installed `installed.json` files.
    #[must_use]
    pub fn new(data_dir: PathBuf) -> Self {
        let mut cores = HashMap::new();
        let mut installed_count = 0;
        for entry in CATALOG {
            let installed = read_installed_meta(&data_dir, entry.emulator_id);
            let has_loaded = loaded(entry.emulator_id).is_some();
            if installed.is_some() || has_loaded {
                installed_count += 1;
            }
            cores.insert(
                entry.emulator_id.to_owned(),
                CoreState { installed, up_to_date: has_loaded, ..CoreState::default() },
            );
        }
        let phase = if installed_count > 0 {
            UpdatePhase::UpToDate { count: installed_count }
        } else {
            UpdatePhase::Idle
        };
        let manifest_url = std::env::var("EMUFORGE_MANIFEST_URL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_MANIFEST_URL.to_owned());
        Self {
            data_dir,
            state: Arc::new(Mutex::new(UpdateSnapshot { phase, cores })),
            version: Arc::new(std::sync::atomic::AtomicU64::new(1)),
            waker: Arc::new(Mutex::new(None)),
            manifest_url,
        }
    }

    /// Monotonic version counter bumped whenever the snapshot changes (lock-free O(1)).
    #[must_use]
    pub fn version(&self) -> u64 {
        self.version.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Attaches the UI waker so background progress refreshes the screen smoothly.
    pub fn set_waker(&self, waker: Waker) {
        *self.waker.lock().unwrap_or_else(PoisonError::into_inner) = Some(waker);
    }

    /// Current update snapshot for rendering progress indicators and checkmarks.
    #[must_use]
    pub fn snapshot(&self) -> UpdateSnapshot {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Re-reads what cores are currently present on disk (`<data_dir>/cores/` + `EMUFORGE_CORES_DIR`)
    /// and reconciles the registry and snapshot immediately without hitting the network.
    #[must_use]
    pub fn refresh_from_disk(&self) -> DiskCoreScan {
        let scan = reload_from_disk(&self.data_dir);
        {
            let mut snap = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            for entry in CATALOG {
                let id = entry.emulator_id;
                let installed = read_installed_meta(&self.data_dir, id);
                let has_loaded = loaded(id).is_some();
                let cs = snap.cores.entry(id.to_owned()).or_default();
                cs.installed = installed;
                if !has_loaded {
                    cs.up_to_date = false;
                } else if !cs.updating {
                    cs.error = None;
                }
            }
            if !matches!(snap.phase, UpdatePhase::Checking | UpdatePhase::Updating { .. }) {
                snap.phase = if scan.total > 0 {
                    UpdatePhase::UpToDate { count: scan.total }
                } else {
                    UpdatePhase::Idle
                };
            }
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        wake(&self.version, &self.waker);
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.version.fetch_add(1, std::sync::atomic::Ordering::Release);
        scan
    }

    /// Triggers an automatic background sync for `needed_emulators` (detected ROM collections +
    /// already installed cores), honoring saved per-core channel preferences (`Stable` default).
    pub fn sync_async(
        &self,
        needed_emulators: Vec<String>,
        channel_overrides: HashMap<String, Channel>,
    ) {
        #[cfg(any(target_os = "android", target_os = "ios"))]
        {
            let _ = (needed_emulators, channel_overrides);
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            let data_dir = self.data_dir.clone();
            let state = Arc::clone(&self.state);
            let version = Arc::clone(&self.version);
            let waker = Arc::clone(&self.waker);
            let url = self.manifest_url.clone();
            // The tests open the whole interface, and none of them is about what is online.
            if cfg!(test) {
                return;
            }
            std::thread::spawn(move || {
                // One at a time: the next one then finds what this one brought, and asks for no more.
                static SYNCS: Mutex<()> = Mutex::new(());
                let _one = SYNCS.lock().unwrap_or_else(PoisonError::into_inner);
                run_sync(
                    &data_dir,
                    &url,
                    &state,
                    &version,
                    &waker,
                    needed_emulators,
                    channel_overrides,
                );
            });
        }
    }

    /// Switches an already-installed emulator to `channel` (`Stable` or `Nightly`) and immediately
    /// fetches & hot-swaps that build in the background.
    pub fn switch_channel_async(&self, emulator_id: String, channel: Channel) {
        let mut overrides = HashMap::new();
        overrides.insert(emulator_id.clone(), channel);
        self.sync_async(vec![emulator_id], overrides);
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn wake(version: &std::sync::atomic::AtomicU64, waker: &Arc<Mutex<Option<Waker>>>) {
    version.fetch_add(1, std::sync::atomic::Ordering::Release);
    if let Some(w) = waker.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        w.wake();
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
fn run_sync(
    data_dir: &Path,
    manifest_url: &str,
    state: &Arc<Mutex<UpdateSnapshot>>,
    version: &std::sync::atomic::AtomicU64,
    waker: &Arc<Mutex<Option<Waker>>>,
    mut targets: Vec<String>,
    channel_overrides: HashMap<String, Channel>,
) {
    // Reconcile disk state first so deleted libraries are noticed and re-downloaded.
    let _ = reload_from_disk(data_dir);

    // Always keep already-installed cores up to date on boot (Chromium style).
    for entry in CATALOG {
        let id = entry.emulator_id;
        if (read_installed_meta(data_dir, id).is_some() || loaded(id).is_some())
            && !targets.iter().any(|t| t == id)
        {
            targets.push(id.to_owned());
        }
    }
    let own = OWN_CORES.read().unwrap_or_else(PoisonError::into_inner).clone();
    targets.retain(|id| !own.contains(id));
    targets.sort();
    targets.dedup();
    if targets.is_empty() {
        let count = loaded_count();
        {
            let mut snap = state.lock().unwrap_or_else(PoisonError::into_inner);
            snap.phase = UpdatePhase::UpToDate { count };
        }
        wake(version, waker);
        return;
    }

    {
        let mut snap = state.lock().unwrap_or_else(PoisonError::into_inner);
        snap.phase = UpdatePhase::Checking;
    }
    wake(version, waker);

    let manifest = match fetch_manifest(manifest_url) {
        Ok(m) => m,
        Err(why) => {
            log::warn!(target: "core", "manifest check failed: {why}");
            let mut snap = state.lock().unwrap_or_else(PoisonError::into_inner);
            snap.phase = UpdatePhase::Offline(why);
            wake(version, waker);
            return;
        }
    };

    let platforms = current_platforms();
    // Record latest tags in snapshot and compute which cores actually need downloading.
    let mut work: Vec<(String, Channel, ManifestRelease, ManifestAsset)> = Vec::new();
    {
        let mut snap = state.lock().unwrap_or_else(PoisonError::into_inner);
        for emu in &manifest.emulators {
            let entry = snap.cores.entry(emu.id.clone()).or_default();
            entry.latest_stable = emu.channels.stable.as_ref().map(|r| r.tag.clone());
            entry.latest_nightly = emu.channels.nightly.as_ref().map(|r| r.tag.clone());
            entry.error = None;
            if !targets.iter().any(|t| t == &emu.id) {
                continue;
            }
            let installed = read_installed_meta(data_dir, &emu.id);
            let preferred = channel_overrides
                .get(&emu.id)
                .copied()
                .or_else(|| installed.as_ref().map(|m| m.channel))
                .unwrap_or(Channel::Stable);
            let Some((resolved_ch, rel, asset)) =
                resolve_channel(&emu.channels, preferred, platforms)
            else {
                let msg = "No compatible core build is available for this platform yet".to_owned();
                entry.error = Some(msg.clone());
                entry.up_to_date = false;
                entry.updating = false;
                core_status_map()
                    .write()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(emu.id.clone(), msg);
                continue;
            };
            let is_current = loaded(&emu.id).is_some()
                && installed.as_ref().is_some_and(|m| {
                    m.channel == resolved_ch
                        && m.tag == rel.tag
                        && (asset.sha256.is_none() || m.sha256 == asset.sha256)
                });
            if is_current {
                entry.up_to_date = true;
                entry.installed = installed;
                core_status_map().write().unwrap_or_else(PoisonError::into_inner).remove(&emu.id);
            } else {
                entry.up_to_date = false;
                entry.updating = true;
                core_downloading_set()
                    .write()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(emu.id.clone());
                work.push((emu.id.clone(), resolved_ch, rel.clone(), asset.clone()));
            }
        }
        // Any target missing from the manifest altogether is also marked unavailable.
        for id in &targets {
            if !manifest.emulators.iter().any(|e| &e.id == id) && loaded(id).is_none() {
                let msg = "Not published in the release manifest yet".to_owned();
                let entry = snap.cores.entry(id.clone()).or_default();
                entry.error = Some(msg.clone());
                entry.up_to_date = false;
                core_status_map()
                    .write()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(id.clone(), msg);
            }
        }
    }
    wake(version, waker);

    let total = work.len();
    for (idx, (id, channel, release, asset)) in work.into_iter().enumerate() {
        {
            let mut snap = state.lock().unwrap_or_else(PoisonError::into_inner);
            snap.phase = UpdatePhase::Updating { current: id.clone(), done: idx, total };
        }
        wake(version, waker);

        let result = download_and_install(data_dir, &id, channel, &release, &asset);
        core_downloading_set().write().unwrap_or_else(PoisonError::into_inner).remove(&id);
        {
            let mut snap = state.lock().unwrap_or_else(PoisonError::into_inner);
            let entry = snap.cores.entry(id.clone()).or_default();
            entry.updating = false;
            match result {
                Ok(meta) => {
                    entry.installed = Some(meta);
                    entry.up_to_date = true;
                    entry.error = None;
                    core_status_map().write().unwrap_or_else(PoisonError::into_inner).remove(&id);
                }
                Err(why) => {
                    log::warn!(target: "core", "failed to update {id}: {why}");
                    entry.error = Some(why.clone());
                    entry.up_to_date = false;
                    core_status_map()
                        .write()
                        .unwrap_or_else(PoisonError::into_inner)
                        .insert(id.clone(), why);
                }
            }
        }
        wake(version, waker);
    }

    let installed_count = loaded_count();
    {
        let mut snap = state.lock().unwrap_or_else(PoisonError::into_inner);
        let issues = targets
            .iter()
            .filter(|id| snap.cores.get(*id).is_some_and(|c| c.error.is_some()))
            .count();
        snap.phase = if issues > 0 {
            UpdatePhase::NeedsAttention { installed: installed_count, issues }
        } else {
            UpdatePhase::UpToDate { count: installed_count }
        };
    }
    wake(version, waker);
}

#[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
/// Fetches a list of cores and reads it.
///
/// # Errors
/// It does not come, or is no list.
pub fn fetch_manifest(url: &str) -> Result<Manifest, String> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(15)))
        .build()
        .new_agent();
    let mut resp = agent
        .get(url)
        .header("User-Agent", "emuforge-frontend/0.1")
        .call()
        .map_err(|e| format!("GET {url}: {e}"))?;
    let body = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    serde_json::from_str(&body).map_err(|e| format!("invalid manifest JSON: {e}"))
}

/// **Downloads a file of a release**, and checks that it is the one that the manifest means.
///
/// # Errors
/// It cannot be downloaded, or it is another file.
#[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
pub fn download_asset(asset: &ManifestAsset) -> Result<Vec<u8>, String> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(120)))
        .build()
        .new_agent();
    let mut resp = agent
        .get(&asset.url)
        .header("User-Agent", "emuforge-frontend/0.1")
        .call()
        .map_err(|e| format!("download failed: {e}"))?;
    let bytes = resp
        .body_mut()
        .with_config()
        .limit(128 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| format!("read failed: {e}"))?;
    let actual = sha256_hex(&bytes);
    match &asset.sha256 {
        Some(expected) if !expected.eq_ignore_ascii_case(&actual) => {
            Err(format!("SHA-256 mismatch for {} (expected {expected}, got {actual})", asset.file))
        }
        _ => Ok(bytes),
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
fn download_and_install(
    data_dir: &Path,
    emulator_id: &str,
    channel: Channel,
    release: &ManifestRelease,
    asset: &ManifestAsset,
) -> Result<InstalledMeta, String> {
    log::info!(
        target: "core",
        "downloading {} ({} {}) from {}",
        emulator_id,
        channel.as_str(),
        release.tag,
        asset.url
    );
    let bytes = download_asset(asset)?;
    let actual_sha = sha256_hex(&bytes);
    let archive = forge_zip::Archive::open(&bytes)
        .map_err(|e| format!("invalid zip archive {}: {e}", asset.file))?;
    let ext = std::env::consts::DLL_EXTENSION;
    let entry_name = archive
        .entries()
        .iter()
        .find(|e| Path::new(e.name()).extension().is_some_and(|x| x.eq_ignore_ascii_case(ext)))
        .map(|e| e.name().to_owned())
        .ok_or_else(|| format!("no .{ext} core library found inside {}", asset.file))?;
    let lib_bytes = archive
        .read_by_name(&entry_name, 256 << 20)
        .map_err(|e| format!("failed to extract {entry_name}: {e}"))?;

    let dir = cores_dir(data_dir).join(emulator_id);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let base_name =
        format!("{emulator_id}_{}_{}.{ext}", channel.as_str(), sanitize_tag(&release.tag));
    let (lib_name, final_path) =
        put_library_or_unique(&dir, &base_name, ext, &lib_bytes).map_err(|e| e.to_string())?;

    // Probe the freshly extracted library to guarantee it is valid `forge-c` before activating it.
    // Remove the file if probing fails so broken or legacy libraries are not left on disk.
    let found = match Found::probe(&final_path) {
        Ok(found) => found,
        Err(why) => {
            let _ = std::fs::remove_file(&final_path);
            return Err(why);
        }
    };
    register(found);

    // Clean up older versioned library files for this core when possible (Windows may keep active
    // DLLs locked until restart, which is safely ignored).
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for old in entries.flatten() {
            let p = old.path();
            if p != final_path && p.extension().is_some_and(|x| x.eq_ignore_ascii_case(ext)) {
                let _ = std::fs::remove_file(p);
            }
        }
    }

    let meta = InstalledMeta {
        emulator: emulator_id.to_owned(),
        channel,
        tag: release.tag.clone(),
        date: release.date.clone(),
        sha256: Some(actual_sha),
        library: lib_name,
    };
    let meta_json = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("installed.json"), meta_json).map_err(|e| e.to_string())?;
    log::info!(
        target: "core",
        "installed {} ({} {})",
        emulator_id,
        channel.as_str(),
        release.tag
    );
    Ok(meta)
}

/// Writes a core library atomically to `dir/base_name`, or to a unique sibling filename if the
/// target is locked by a previously loaded DLL (Windows live channel switch back to an earlier tag).
#[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
fn put_library_or_unique(
    dir: &Path,
    base_name: &str,
    ext: &str,
    bytes: &[u8],
) -> std::io::Result<(String, PathBuf)> {
    let preferred = dir.join(base_name);
    if put_library(&preferred, bytes).is_ok() {
        return Ok((base_name.to_owned(), preferred));
    }
    static ALT_CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = ALT_CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let stem = base_name.strip_suffix(&format!(".{ext}")).unwrap_or(base_name);
    let alt_name = format!("{stem}_{}-{seq}.{ext}", std::process::id());
    let alt_path = dir.join(&alt_name);
    put_library(&alt_path, bytes)?;
    Ok((alt_name, alt_path))
}

/// Puts a library in its place, whole: through a file that only this call writes. One that another
/// program or thread still wrote to would be cut short under whoever has loaded it.
#[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
fn put_library(at: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let call = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut name = at.as_os_str().to_owned();
    name.push(format!(".{}-{call}.tmp", std::process::id()));
    let own = PathBuf::from(name);
    let put = std::fs::write(&own, bytes).and_then(|()| std::fs::rename(&own, at));
    if put.is_err() {
        let _ = std::fs::remove_file(&own);
    }
    put
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn sanitize_tag(tag: &str) -> String {
    tag.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' })
        .collect()
}

/// Lowercase SHA-256 hex digest of `bytes`.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().fold(String::with_capacity(64), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_library_in_its_place_is_never_cut_short() {
        let dir = tempfile::tempdir().expect("a folder");
        let at = dir.path().join("core.so");
        let bytes = vec![7u8; 3 << 20];
        std::thread::scope(|all| {
            for _ in 0..4 {
                all.spawn(|| {
                    for _ in 0..25 {
                        put_library(&at, &bytes).expect("it is written");
                        // As a program has it that loaded it: this file, whatever is put there next.
                        let loaded = std::fs::File::open(&at).expect("it is there");
                        for _ in 0..20 {
                            let now = loaded.metadata().expect("it is open").len();
                            assert_eq!(now, bytes.len() as u64);
                            std::thread::yield_now();
                        }
                    }
                });
            }
        });
        assert_eq!(
            std::fs::read_dir(dir.path()).expect("the folder").count(),
            1,
            "nothing is left"
        );
    }

    #[test]
    fn catalog_covers_all_emuforge_systems_uniquely() {
        assert_eq!(CATALOG.len(), 26);
        let mut folders = std::collections::HashSet::new();
        let mut emus = std::collections::HashSet::new();
        for entry in CATALOG {
            assert!(folders.insert(entry.folder), "duplicate folder {}", entry.folder);
            assert!(emus.insert(entry.emulator_id), "duplicate emulator {}", entry.emulator_id);
            assert!(!entry.extensions.is_empty());
        }
    }

    #[test]
    fn resolve_channel_prefers_stable_and_falls_back_to_nightly() {
        let json = serde_json::json!({
            "stable": null,
            "nightly": {
                "tag": "abc1234",
                "date": "2026-12-12",
                "assets": [
                    {
                        "file": "nesemu-abc1234-x86_64-linux-libretro.zip",
                        "url": "https://example.invalid/nes.zip",
                        "kind": "core",
                        "capabilities": ["emuforge-c", "libretro"],
                        "platform": "linux-x86_64",
                        "sha256": "deadbeef"
                    }
                ]
            }
        });
        let channels: ManifestChannels = serde_json::from_value(json).unwrap();
        let (ch, rel, asset) =
            resolve_channel(&channels, Channel::Stable, &["linux-x86_64"]).unwrap();
        assert_eq!(ch, Channel::Nightly);
        assert_eq!(rel.tag, "abc1234");
        assert_eq!(asset.file, "nesemu-abc1234-x86_64-linux-libretro.zip");
    }

    #[test]
    fn resolve_channel_uses_stable_when_present() {
        let json = serde_json::json!({
            "stable": {
                "tag": "0.0.1",
                "date": "2026-12-12",
                "assets": [
                    {
                        "file": "xbemu-0.0.1-x86_64-linux-core.zip",
                        "url": "https://example.invalid/xb-stable.zip",
                        "kind": "core",
                        "capabilities": ["emuforge-c"],
                        "platform": "linux-x86_64"
                    }
                ]
            },
            "nightly": {
                "tag": "def5678",
                "date": "2026-12-12",
                "assets": [
                    {
                        "file": "xbemu-def5678-x86_64-linux-core.zip",
                        "url": "https://example.invalid/xb-nightly.zip",
                        "kind": "core",
                        "capabilities": ["emuforge-c"],
                        "platform": "linux-x86_64"
                    }
                ]
            }
        });
        let channels: ManifestChannels = serde_json::from_value(json).unwrap();
        let (ch, rel, _) = resolve_channel(&channels, Channel::Stable, &["linux-x86_64"]).unwrap();
        assert_eq!(ch, Channel::Stable);
        assert_eq!(rel.tag, "0.0.1");
        let (ch2, rel2, _) =
            resolve_channel(&channels, Channel::Nightly, &["linux-x86_64"]).unwrap();
        assert_eq!(ch2, Channel::Nightly);
        assert_eq!(rel2.tag, "def5678");
    }

    #[test]
    fn pick_core_asset_separates_linux_glibc_and_musl() {
        let release: ManifestRelease = serde_json::from_value(serde_json::json!({
            "tag": "abc1234",
            "date": "2026-12-12",
            "assets": [
                {
                    "file": "nesemu-abc1234-x86_64-linux-libretro.zip",
                    "url": "https://example.invalid/x86-glibc.zip",
                    "kind": "core",
                    "capabilities": ["emuforge-c", "libretro"],
                    "platform": "linux-x86_64"
                },
                {
                    "file": "nesemu-abc1234-x86_64-linux-musl-libretro.zip",
                    "url": "https://example.invalid/x86-musl.zip",
                    "kind": "core",
                    "capabilities": ["emuforge-c", "libretro"],
                    "platform": "linux-x86_64-musl"
                },
                {
                    "file": "nesemu-abc1234-aarch64-linux-libretro.zip",
                    "url": "https://example.invalid/arm64-glibc.zip",
                    "kind": "core",
                    "capabilities": ["emuforge-c", "libretro"],
                    "platform": "linux-arm64"
                },
                {
                    "file": "nesemu-abc1234-aarch64-linux-musl-libretro.zip",
                    "url": "https://example.invalid/arm64-musl.zip",
                    "kind": "core",
                    "capabilities": ["emuforge-c", "libretro"],
                    "platform": "linux-arm64-musl"
                }
            ]
        }))
        .unwrap();

        assert_eq!(
            pick_core_asset(&release, &["linux-x86_64"]).unwrap().file,
            "nesemu-abc1234-x86_64-linux-libretro.zip"
        );
        assert_eq!(
            pick_core_asset(&release, &["linux-x86_64-musl"]).unwrap().file,
            "nesemu-abc1234-x86_64-linux-musl-libretro.zip"
        );
        assert_eq!(
            pick_core_asset(&release, &["linux-arm64"]).unwrap().file,
            "nesemu-abc1234-aarch64-linux-libretro.zip"
        );
        assert_eq!(
            pick_core_asset(&release, &["linux-arm64-musl"]).unwrap().file,
            "nesemu-abc1234-aarch64-linux-musl-libretro.zip"
        );
    }

    #[test]
    fn every_catalog_system_has_a_bundled_png_icon() {
        for entry in CATALOG {
            let bytes = bundled_icon(entry.emulator_id)
                .unwrap_or_else(|| panic!("missing bundled icon for {}", entry.emulator_id));
            assert!(
                forge_app::desktop::decode_png(bytes).is_some(),
                "invalid PNG for {}",
                entry.emulator_id
            );
        }
    }

    #[test]
    fn put_library_or_unique_writes_atomic_file_and_survives_overwrite() {
        let tmp = tempfile::tempdir().unwrap();
        let (name1, path1) =
            put_library_or_unique(tmp.path(), "nesemu_stable_0.0.1.so", "so", b"v1").unwrap();
        assert_eq!(name1, "nesemu_stable_0.0.1.so");
        assert_eq!(std::fs::read(&path1).unwrap(), b"v1");

        let (name2, path2) =
            put_library_or_unique(tmp.path(), "nesemu_stable_0.0.1.so", "so", b"v2").unwrap();
        assert_eq!(name2, "nesemu_stable_0.0.1.so");
        assert_eq!(std::fs::read(&path2).unwrap(), b"v2");
    }
}
