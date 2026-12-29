//! **What a game is**, from its file alone: our own id, as the emulator's lab has it, the hashes
//! that other catalogs key games by, and what the game says of itself.
//!
//! When the system's dynamic `forge-c` core is installed, [`identify`] delegates canonical game
//! identification (`emuforge_identify`) directly to the core so the frontend links zero emulator
//! crates. When a core has not been downloaded yet, lightweight header-aware fallback hashing
//! identifies cartridges immediately so the library populates without waiting.

use std::borrow::Cow;
use std::fmt::Write as _;
use std::path::Path;

use md5::Md5;
use sha1::{Digest, Sha1};
use sha2::Sha256;

/// What a file was found to be.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Identity {
    /// Our own id: the SHA-1 of a cartridge's data, disc id, or Xbox title id.
    pub id: String,
    /// The hashes of the whole game file, for cartridges.
    pub file: Option<Hashes>,
    /// The hashes of its data, without a header, where that is not the whole file.
    pub data: Option<Hashes>,
    /// The name that the game has in itself, if it has one.
    pub label: Option<String>,
    /// Its serial or product code, if it has one.
    pub serial: Option<String>,
    /// Its regions, as it says them.
    pub region: Option<String>,
    /// Its version, if it says one.
    pub version: Option<String>,
}

/// The folder of the arcade's system, whose games are known by their set's name.
pub const ARCADE_FOLDER: &str = "arcade";

/// The folder of the Neo Geo, whose cartridges are sets too, as MAME has them.
pub const NEOGEO_FOLDER: &str = "neogeo";

/// The folder of the Switch 2, whose containers (`.nx`, `.nup`) are identified by `nx2emu`
/// (16-hex program id + NACP title) and matched on IGDB by title rather than standard ROM hashes.
pub const NX2_FOLDER: &str = "nx2";

/// The Neo Geo's sets, by their ZIPs' names, in the order of the list.
fn neogeo_sets() -> &'static [(&'static str, &'static str)] {
    static SETS: std::sync::OnceLock<Vec<(&str, &str)>> = std::sync::OnceLock::new();
    SETS.get_or_init(|| {
        let all = include_str!("../assets/titles/neogeo-sets.tsv").lines();
        all.filter(|line| !line.starts_with('#')).filter_map(|l| l.split_once('\t')).collect()
    })
}

/// The Neo Geo's set that a ZIP is of, and its name.
pub fn neogeo_set(path: &Path) -> Option<(&'static str, &'static str)> {
    static BY_NAME: std::sync::OnceLock<std::collections::HashMap<&str, &str>> =
        std::sync::OnceLock::new();
    if !path.extension().is_some_and(|end| end.eq_ignore_ascii_case("zip")) {
        return None;
    }
    let sets = BY_NAME.get_or_init(|| neogeo_sets().iter().copied().collect());
    let file = path.file_stem()?.to_str()?.to_ascii_lowercase();
    sets.get_key_value(file.as_str()).map(|(set, name)| (*set, *name))
}

/// The set of a Neo Geo's game by its name, as a disc or a `.neo` file has it.
pub fn neogeo_set_named(name: &str) -> Option<&'static str> {
    let plain = |name: &str| {
        let name = name.split(['(', '[']).next().unwrap_or_default().trim();
        let name = name.strip_suffix(", The").unwrap_or(name).to_lowercase();
        let words: String = name.chars().filter(|c| c.is_alphanumeric()).collect();
        words.strip_prefix("the").map(str::to_owned).unwrap_or(words)
    };
    let names = |all: &str| {
        all.split(['/', '~']).map(plain).filter(|name| !name.is_empty()).collect::<Vec<_>>()
    };
    let wanted = names(name);
    // The first of a game's sets is its usual one.
    (neogeo_sets().iter())
        .find(|(_, label)| {
            names(label.split(['(', '[']).next().unwrap_or(label))
                .iter()
                .any(|n| wanted.contains(n))
        })
        .map(|(set, _)| *set)
}

/// **The id of an arcade set**, as cabemu makes it from its parent's name.
pub fn set_id(parent: &str) -> String {
    hex(&Sha1::digest(format!("cabemu:set:{}", parent.to_ascii_lowercase()).as_bytes()))
}

/// **The fallback id of a Neo Geo ZIP set** by its short MAME set name.
pub fn set_id_neogeo(set: &str) -> String {
    hex(&Sha1::digest(format!("neogeo:set:{set}").as_bytes()))
}

/// **What an arcade set is**: what the core says of it, with the set's name as its serial. A ZIP
/// of chips has no hash that a catalog knows, and its name is the same in every one of them.
///
/// Until the core is there, the file's name stands in, without a label
/// ([`crate::library::Library::waits_for_core`] asks again then).
fn identify_arcade(entry: &crate::cores::CatalogEntry, path: &Path) -> Result<Identity, String> {
    #[cfg(not(target_family = "wasm"))]
    if let Some(core) = crate::cores::loaded(entry.emulator_id) {
        let found = core.identify(path).map_err(|why| {
            log::debug!(target: "library", "{}: {why}", path.display());
            arcade_refusal(core)
        })?;
        return Ok(Identity {
            id: found.id,
            label: found.label,
            serial: found.serial,
            region: found.region,
            version: found.version,
            ..Identity::default()
        });
    }
    #[cfg(target_family = "wasm")]
    let _ = entry;
    let name = path.file_stem().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    Ok(Identity { id: set_id(&name), serial: Some(name), ..Identity::default() })
}

/// Why a set is not known, with the core's build: a newer one may know it, and is asked again.
#[cfg(not(target_family = "wasm"))]
pub fn arcade_refusal(core: &forge_c::host::Found) -> String {
    let build = core.commit.as_deref().unwrap_or(&core.version);
    format!("{} {build} does not know this set", core.name)
}

/// The hashes of some bytes, in lower-case hexadecimal.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Hashes {
    /// CRC32.
    pub crc32: String,
    /// MD5.
    pub md5: String,
    /// SHA-1.
    pub sha1: String,
    /// SHA-256.
    pub sha256: String,
}

impl Hashes {
    /// The hashes of `bytes`.
    pub fn of(bytes: &[u8]) -> Self {
        Self {
            crc32: format!("{:08x}", crc32fast::hash(bytes)),
            md5: hex(&Md5::digest(bytes)),
            sha1: hex(&Sha1::digest(bytes)),
            sha256: hex(&Sha256::digest(bytes)),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut all, byte| {
        let _ = write!(all, "{byte:02x}");
        all
    })
}

/// How a system's games are identified.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An official emuforge system backed by a dynamic `forge-c` core.
    Catalog(&'static crate::cores::CatalogEntry),
    /// A system that only libretro cores play: the whole file, which is its id.
    Other,
}

/// **What the game in `path` is.**
///
/// # Errors
/// The file cannot be read, or is not a game of this kind.
pub fn identify(kind: Kind, path: &Path) -> Result<Identity, String> {
    match kind {
        Kind::Other => whole_file(path),
        Kind::Catalog(entry) => identify_catalog(entry, path),
    }
}

fn identify_catalog(entry: &crate::cores::CatalogEntry, path: &Path) -> Result<Identity, String> {
    if entry.folder == ARCADE_FOLDER {
        return identify_arcade(entry, path);
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = path;
        return Err("ROM identification runs on emuserver in the browser".into());
    }
    #[cfg(not(target_family = "wasm"))]
    {
        // 1. Ask the dynamically loaded `forge-c` core first for canonical game id + metadata.
        let core_id =
            crate::cores::loaded(entry.emulator_id).and_then(|found| found.identify(path).ok());

        // For disc-based systems (Xbox, Mega CD, PC Engine CD, PS1, PS2, Dreamcast, GameCube,
        // Neo Geo CD) and Switch 2 containers (`.nx`, `.nup`), avoid reading/hashing gigabyte
        // images into memory. Skip `Disc::is_in_zip` entirely for pure cartridge systems so zipped
        // cartridge ROMs are not opened an extra time.
        let has_discs = entry.folder == "xbox"
            || entry.extensions.iter().any(|e| {
                matches!(
                    *e,
                    "cue" | "chd" | "iso" | "xiso" | "rvz" | "wia" | "gcm" | "ciso" | "gcz"
                )
            });
        if entry.folder == "xbox" || entry.folder == NX2_FOLDER || (has_discs && is_disc(path)) {
            if let Some(id) = core_id {
                let mut identity = Identity {
                    id: id.id,
                    label: id.label,
                    serial: id.serial,
                    region: id.region,
                    version: id.version,
                    ..Identity::default()
                };
                if entry.folder == "md" && identity.label.is_none() {
                    try_mega_cd_header(path, &mut identity);
                }
                return Ok(identity);
            }
            // Fallback before the core finishes downloading: lightweight header/size fingerprint.
            return fallback_disc(entry.folder, path);
        }

        // A Neo Geo's cartridge in a ZIP is a set of chips. No catalog has a hash of that, but each has
        // its name. Without a label, the core is asked about it again.
        if entry.folder == NEOGEO_FOLDER
            && let Some((set, name)) = neogeo_set(path)
        {
            let known = core_id.filter(|core| !core.id.is_empty());
            return Ok(Identity {
                label: known.as_ref().map(|core| core.label.clone().unwrap_or_else(|| name.into())),
                id: known.map_or_else(
                    || hex(&Sha1::digest(format!("neogeo:set:{set}").as_bytes())),
                    |core| core.id,
                ),
                serial: Some(set.into()),
                ..Identity::default()
            });
        }

        // 2. Cartridge systems: read the file once to compute standard hashes (CRC32/MD5/SHA1/SHA256)
        //    for metadata providers (REG-Vault, Hasheous, No-Intro) and merge with core_id if present.
        let exts: Vec<&str> = entry
            .extensions
            .iter()
            .copied()
            .filter(|&e| !matches!(e, "zip" | "cue" | "chd" | "m3u"))
            .collect();
        let file = forge_app::files::read_game(path, &exts)?;
        let data = strip_header(entry.folder, &file)?;
        let whole = Hashes::of(&file);
        let stripped = match &data {
            Cow::Borrowed(slice) => slice.len() != file.len(),
            Cow::Owned(vec) => vec.as_slice() != file.as_slice(),
        };
        let hashed = stripped.then(|| Hashes::of(&data));

        let id = core_id
            .as_ref()
            .filter(|c| !c.id.is_empty())
            .map(|c| c.id.clone())
            .unwrap_or_else(|| hashed.as_ref().unwrap_or(&whole).sha1.clone());

        let mut identity = Identity {
            id,
            file: Some(whole),
            data: hashed,
            label: core_id.as_ref().and_then(|c| c.label.clone()),
            serial: core_id.as_ref().and_then(|c| c.serial.clone()),
            region: core_id.as_ref().and_then(|c| c.region.clone()),
            version: core_id.as_ref().and_then(|c| c.version.clone()),
        };

        match entry.folder {
            "md" if identity.label.is_none() => sega_header(&data, &mut identity),
            "n64" if identity.label.is_none() => n64_header(&data, &mut identity),
            _ => {}
        }

        Ok(identity)
    }
}

/// Whether the game in `path` is identified by its core rather than by whole-file cartridge
/// hashes (discs, Xbox images, and Switch 2 `.nx`/`.nup` containers).
pub fn needs_core_id(folder: &str, path: &Path) -> bool {
    folder == NX2_FOLDER || is_disc_of(folder, path)
}

/// Whether the game in `path` is a disc, whose own id only its core can read.
pub fn is_disc_of(folder: &str, path: &Path) -> bool {
    let end = path.extension().unwrap_or_default();
    folder == "xbox"
        || ["cue", "chd", "iso", "xiso", "m3u", "gdi", "cdi", "rvz", "wia", "gcm", "ciso", "gcz"]
            .iter()
            .any(|kind| end.eq_ignore_ascii_case(kind))
        // A cartridge is in a ZIP as well, where a disc's system has some.
        || (["psx", "ps2", "dc", "gc"].contains(&folder) && end.eq_ignore_ascii_case("zip"))
}

fn is_disc(path: &Path) -> bool {
    let end = path.extension().unwrap_or_default();
    ["cue", "chd", "iso", "xiso", "xbe", "m3u", "gdi", "cdi", "rvz", "wia", "gcm", "ciso", "gcz"]
        .iter()
        .any(|kind| end.eq_ignore_ascii_case(kind))
        || forge_disc::Disc::is_in_zip(path)
}

/// Strips standard dumper/copier headers so fallback hashes match No-Intro and core lab IDs.
fn strip_header<'a>(folder: &str, file: &'a [u8]) -> Result<Cow<'a, [u8]>, String> {
    match folder {
        "nes" => {
            if file.starts_with(b"NES\x1a") {
                Ok(Cow::Borrowed(file.get(16..).ok_or("there is no game in it")?))
            } else if file.len() >= 16 && (file.starts_with(b"FDS\x1a") || file.len() >= 65500) {
                Ok(Cow::Borrowed(file))
            } else {
                Err("there is no game in it".into())
            }
        }
        "snes" => {
            if file.len() % 1024 == 512 {
                Ok(Cow::Borrowed(&file[512..]))
            } else {
                Ok(Cow::Borrowed(file))
            }
        }
        "md" => {
            // Super Magic Drive (.smd) interleaved 512-byte header format.
            if file.len() >= 512 + 16384
                && file.len() % 16384 == 512
                && file.get(8) == Some(&0xaa)
                && file.get(9) == Some(&0xbb)
            {
                let mut out = Vec::with_capacity(file.len() - 512);
                for chunk in file[512..].as_chunks::<16384>().0 {
                    let (odd, even) = chunk.split_at(8192);
                    for i in 0..8192 {
                        out.push(even[i]);
                        out.push(odd[i]);
                    }
                }
                Ok(Cow::Owned(out))
            } else {
                Ok(Cow::Borrowed(file))
            }
        }
        "n64" => Ok(normalize_n64(file)),
        "lynx" => {
            if file.starts_with(b"LYNX") && file.len() > 64 {
                Ok(Cow::Borrowed(&file[64..]))
            } else {
                Ok(Cow::Borrowed(file))
            }
        }
        "pcengine" => {
            if file.len() % 1024 == 512 {
                Ok(Cow::Borrowed(&file[512..]))
            } else {
                Ok(Cow::Borrowed(file))
            }
        }
        "atari2600" => {
            // Atari 7800 .a78 has a 128-byte header starting with "\x01ATARI7800".
            if file.len() > 128 && file.get(1..10) == Some(b"ATARI7800") {
                Ok(Cow::Borrowed(&file[128..]))
            } else {
                Ok(Cow::Borrowed(file))
            }
        }
        _ => Ok(Cow::Borrowed(file)),
    }
}

/// Converts .v64 (byte-swapped) and .n64 (word-swapped) ROMs into canonical big-endian .z64 order.
fn normalize_n64(file: &[u8]) -> Cow<'_, [u8]> {
    if file.len() < 4 {
        return Cow::Borrowed(file);
    }
    match &file[..4] {
        // Byte-swapped (.v64): swap every 2 bytes
        [0x37, 0x80, 0x40, 0x12] => {
            let mut out = file.to_vec();
            for pair in out.as_chunks_mut::<2>().0 {
                pair.swap(0, 1);
            }
            Cow::Owned(out)
        }
        // Little-endian (.n64): reverse every 4 bytes
        [0x40, 0x12, 0x37, 0x80] => {
            let mut out = file.to_vec();
            for word in out.as_chunks_mut::<4>().0 {
                word.reverse();
            }
            Cow::Owned(out)
        }
        _ => Cow::Borrowed(file),
    }
}

/// Lightweight fallback disc identification before the core finishes downloading.
fn fallback_disc(folder: &str, path: &Path) -> Result<Identity, String> {
    if folder == "md" {
        let mut identity = Identity::default();
        if let Ok(mut disc) = forge_disc::Disc::open_start(path) {
            let mut buf = Vec::new();
            for track in disc.tracks() {
                buf.extend_from_slice(&track.start.to_le_bytes());
                buf.extend_from_slice(&track.end.to_le_bytes());
            }
            let mut raw = [0u8; forge_disc::SECTOR];
            if disc.read(0, &mut raw).is_ok() {
                let sector = &raw[16..16 + 2048];
                buf.extend_from_slice(sector);
                sega_header(sector, &mut identity);
            }
            identity.id = hex(&Sha1::digest(&buf));
            return Ok(identity);
        }
    }
    // Hash first 64 KiB + file size so scanning stays instantaneous on large disc images.
    let mut head = Vec::new();
    let mut size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if let Ok(mut file) = forge_disc::opened::open(path) {
        use std::io::Read;
        if size == 0 {
            size = file.metadata().map(|m| m.len()).unwrap_or(0);
        }
        let _ = file.by_ref().take(65536).read_to_end(&mut head);
    }
    head.extend_from_slice(&size.to_le_bytes());
    let id = hex(&Sha1::digest(&head));
    Ok(Identity { id, ..Identity::default() })
}

fn try_mega_cd_header(path: &Path, identity: &mut Identity) {
    if let Ok(mut disc) = forge_disc::Disc::open_start(path) {
        let mut raw = [0u8; forge_disc::SECTOR];
        if disc.read(0, &mut raw).is_ok() {
            sega_header(&raw[16..16 + 2048], identity);
        }
    }
}

/// A game of a system that only libretro cores play: the whole file's hashes, and its SHA-1 as
/// its id.
fn whole_file(path: &Path) -> Result<Identity, String> {
    if path.extension().is_some_and(|end| end.eq_ignore_ascii_case("zip")) {
        return Err("a game in a ZIP of this system is not identified".into());
    }
    let mut opened = forge_disc::opened::open(path).map_err(|e| e.to_string())?;
    let size = opened.metadata().map_err(|e| e.to_string())?.len();
    if size > 256 << 20 {
        return Err("it is too large to be identified by its hashes".into());
    }
    let mut file = Vec::with_capacity(size as usize);
    std::io::Read::read_to_end(&mut opened, &mut file).map_err(|e| e.to_string())?;
    let whole = Hashes::of(&file);
    Ok(Identity { id: whole.sha1.clone(), file: Some(whole), ..Identity::default() })
}

/// The header of a Mega Drive cartridge or Mega CD disc, at 0x100: the overseas title (or the
/// domestic one), the serial and the regions.
fn sega_header(data: &[u8], identity: &mut Identity) {
    let text = |at: usize, len: usize| data.get(at..at + len).and_then(clean);
    if !data.get(0x100..0x104).is_some_and(|sega| sega.eq_ignore_ascii_case(b"SEGA")) {
        return;
    }
    identity.label = text(0x150, 48).or_else(|| text(0x120, 48));
    identity.serial = text(0x180, 14);
    identity.region = text(0x1f0, 3);
}

/// The header of a Nintendo 64 ROM: the title at 0x20 and the game's code at 0x3b, with its
/// version after it.
fn n64_header(data: &[u8], identity: &mut Identity) {
    identity.label = data.get(0x20..0x34).and_then(clean);
    identity.serial = data.get(0x3b..0x3f).and_then(clean);
    identity.region = data.get(0x3e..0x3f).and_then(clean);
    identity.version = data.get(0x3f).map(|v| format!("1.{v}"));
}

/// Printable ASCII, with its spaces made single, or nothing.
fn clean(bytes: &[u8]) -> Option<String> {
    let text: String = bytes
        .iter()
        .map(|&b| if (0x20..0x7f).contains(&b) { char::from(b) } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_are_the_known_ones() {
        let hashes = Hashes::of(b"abc");
        assert_eq!(hashes.crc32, "352441c2");
        assert_eq!(hashes.md5, "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(hashes.sha1, "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(
            hashes.sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn a_nes_game_is_known_by_its_data_without_the_header() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("game.nes");
        let mut file = b"NES\x1a".to_vec();
        file.resize(16, 0);
        file.extend([7u8; 32]);
        std::fs::write(&path, &file).expect("a file");
        let nes = crate::cores::by_folder("nes").expect("nes catalog entry");
        let identity = identify(Kind::Catalog(nes), &path).expect("a game");
        assert_eq!(identity.id, hex(&Sha1::digest([7u8; 32])));
        assert_eq!(identity.file.expect("the file's").sha1, hex(&Sha1::digest(&file)));
        assert!(identity.data.is_some());
    }

    #[test]
    fn a_sega_header_gives_the_title_serial_and_regions() {
        let mut data = vec![0u8; 0x200];
        data[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        data[0x120..0x130].copy_from_slice(b"DOMESTIC NAME   ");
        data[0x150..0x168].copy_from_slice(b"OVERSEAS    NAME        ");
        data[0x180..0x18e].copy_from_slice(b"GM 00001009-00");
        data[0x1f0..0x1f3].copy_from_slice(b"JUE");
        let mut identity = Identity::default();
        sega_header(&data, &mut identity);
        assert_eq!(identity.label.as_deref(), Some("OVERSEAS NAME"));
        assert_eq!(identity.serial.as_deref(), Some("GM 00001009-00"));
        assert_eq!(identity.region.as_deref(), Some("JUE"));
    }

    #[test]
    fn switch2_containers_skip_full_cartridge_hashing() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("Sample Switch 2 Game.nx");
        std::fs::write(&path, b"NX2-TEST-HEADER-BYTES").expect("a file");
        let nx2 = crate::cores::by_folder(NX2_FOLDER).expect("nx2 catalog entry");
        assert!(!is_disc_of(NX2_FOLDER, &path));
        assert!(needs_core_id(NX2_FOLDER, &path));
        let identity = identify(Kind::Catalog(nx2), &path).expect("nx2 identity");
        assert!(!identity.id.is_empty());
        assert!(identity.file.is_none(), "nx2 must not compute whole-file cartridge hashes");
        assert!(identity.data.is_none());
    }
}

#[cfg(test)]
mod neogeo_tests {
    use super::*;

    #[test]
    fn a_neo_geos_game_has_its_sets_name() {
        assert_eq!(neogeo_set(Path::new("/x/kof2000.zip")).map(|s| s.0), Some("kof2000"));
        assert_eq!(neogeo_set(Path::new("/x/KOF2000.ZIP")).map(|s| s.0), Some("kof2000"));
        assert_eq!(neogeo_set(Path::new("/x/kof2000.neo")), None);
        let named = neogeo_set_named;
        assert_eq!(named("Sonic Wings 3 ~ Aero Fighters 3 (Japan) (En,Ja)"), Some("sonicwi3"));
        assert_eq!(named("King of Fighters 2000, The"), Some("kof2000"));
        assert_eq!(named("The King of Fighters 2000"), Some("kof2000"));
        assert_eq!(named("No Such Game"), None);
        assert_eq!(named(""), None);
    }
}
