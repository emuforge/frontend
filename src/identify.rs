//! **What a game is**, from its file alone: our own id, as the emulator's lab has it, the hashes
//! that other catalogs key games by, and what the game says of itself.
//!
//! - **A cartridge** is hashed. Our id is the SHA-1 of its data without what a dumper added, by
//!   the core's own function, as its lab does. Other catalogs key the whole file (the one in a
//!   ZIP, not the ZIP) or its data, so both are hashed: CRC32, MD5, SHA-1 and SHA-256.
//! - **A disc** is not hashed: the same disc is many kinds of image, each with another hash, and
//!   reading all of it is slow. It is known by what is written at its start: mdemu's id (where
//!   its tracks are, and its first sectors) and the Mega CD's header, or the Xbox's certificate.
//!
//! Every function only reads, and reads a file once.

use std::fmt::Write as _;
use std::path::Path;

use md5::Md5;
use sha1::{Digest, Sha1};
use sha2::Sha256;

/// What a file was found to be.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    /// Our own id: the SHA-1 of a cartridge's data, mdemu's id of a disc, or an Xbox title's id.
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

/// The hashes of some bytes, in lower-case hexadecimal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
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
    /// NES: an iNES file, without its 16 bytes of header.
    Nes,
    /// SG-1000 and SC-3000: the whole file, as sgemu's lab has it (`sgemu_core::lab::identify`).
    Sg1000,
    /// Master System and Game Gear: the whole file, as msemu's lab has it
    /// (`msemu_core::lab::identify`). A `.gg` file and a `.sms` one are both read.
    MasterSystem,
    /// SNES: without a copier's 512 bytes.
    Snes,
    /// Mega Drive, 32X and Mega CD: cartridges without a copier's header, and discs.
    MegaDrive,
    /// Nintendo 64: the ROM in its own byte order.
    N64,
    /// Xbox: the disc's certificate.
    Xbox,
    /// A system that only libretro cores play: the whole file, which is its id.
    Other,
}

/// The files that each kind reads whole as cartridges (a ZIP may have one of them).
fn cartridges(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Nes => &["nes"],
        Kind::Sg1000 => &["sg", "sc"],
        Kind::MasterSystem => &["gg", "sms"],
        Kind::Snes => &["sfc", "smc"],
        Kind::MegaDrive => &["md", "gen", "smd", "bin", "32x"],
        Kind::N64 => &["z64", "n64", "v64"],
        Kind::Xbox | Kind::Other => &[],
    }
}

/// **What the game in `path` is.**
///
/// # Errors
/// The file cannot be read, or is not a game of this kind.
pub fn identify(kind: Kind, path: &Path) -> Result<Identity, String> {
    match kind {
        Kind::Xbox => xbox(path),
        Kind::Other => whole_file(path),
        Kind::MegaDrive if is_disc(path) => mega_cd(path),
        _ => cartridge(kind, path),
    }
}

fn is_disc(path: &Path) -> bool {
    let end = path.extension().unwrap_or_default();
    ["cue", "chd"].iter().any(|kind| end.eq_ignore_ascii_case(kind))
        || forge_disc::Disc::is_in_zip(path)
}

fn cartridge(kind: Kind, path: &Path) -> Result<Identity, String> {
    let file = forge_app::files::read_game(path, cartridges(kind))?;
    let data: Vec<u8> = match kind {
        Kind::Nes => file.get(16..).ok_or("there is no game in it")?.to_vec(),
        Kind::Sg1000 | Kind::MasterSystem => file.clone(),
        Kind::Snes => snesemu_core::cartridge::without_copier(&file).to_vec(),
        Kind::MegaDrive => mdemu_core::cartridge_data(&file),
        Kind::N64 => n64_cart::Rom::from_file(file.clone()).map_err(|why| why.0)?.data().to_vec(),
        Kind::Xbox | Kind::Other => unreachable!("not a cartridge of ours"),
    };
    let whole = Hashes::of(&file);
    let hashed = (data != file).then(|| Hashes::of(&data));
    let id = match kind {
        Kind::Sg1000 => sgemu_core::lab::identify(&data),
        Kind::MasterSystem => msemu_core::lab::identify(&data),
        _ => hashed.as_ref().unwrap_or(&whole).sha1.clone(),
    };
    let mut identity = Identity { id, file: Some(whole), data: hashed, ..Identity::default() };
    match kind {
        Kind::MegaDrive => sega_header(&data, &mut identity),
        Kind::N64 => n64_header(&data, &mut identity),
        _ => {}
    }
    Ok(identity)
}

/// A game of a system that only libretro cores play: the whole file's hashes, and its SHA-1 as
/// its id. A ZIP is not looked in, as the system's kinds of file are the core's.
fn whole_file(path: &Path) -> Result<Identity, String> {
    if path.extension().is_some_and(|end| end.eq_ignore_ascii_case("zip")) {
        return Err("a game in a ZIP of this system is not identified".into());
    }
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > 256 << 20 {
        return Err("it is too large to be identified by its hashes".into());
    }
    let file = std::fs::read(path).map_err(|e| e.to_string())?;
    let whole = Hashes::of(&file);
    Ok(Identity { id: whole.sha1.clone(), file: Some(whole), ..Identity::default() })
}

fn mega_cd(path: &Path) -> Result<Identity, String> {
    let mut disc = mdemu_disc::Disc(forge_disc::Disc::open_start(path)?);
    let data = mdemu_disc::disc_data(&mut disc);
    let mut identity = Identity { id: hex(&Sha1::digest(&data)), ..Identity::default() };
    // The first sector's data is after where the tracks are: 14 bytes for each.
    let tracks = disc.0.tracks().len() * 14;
    if let Some(first) = data.get(tracks..tracks + 2048) {
        sega_header(first, &mut identity);
    }
    Ok(identity)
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

fn xbox(path: &Path) -> Result<Identity, String> {
    // A disc image is opened as forge opens a game: one in a folder that Android's picker gave is
    // read through its grant.
    xb_formats::block::set_opener(forge_disc::opened::open);
    let info = xb_core::disc_info(path)?;
    let region = [(1, "NA"), (2, "JP"), (4, "EU")]
        .iter()
        .filter(|(bit, _)| info.region & bit != 0)
        .map(|(_, name)| *name)
        .collect::<Vec<_>>()
        .join(", ");
    Ok(Identity {
        id: format!("{:08x}", info.title_id),
        label: clean(info.title.as_bytes()).or(Some(info.title)),
        serial: Some(format!("{:08X}", info.title_id)),
        region: (!region.is_empty()).then_some(region),
        version: Some(format!("{}", info.version)),
        ..Identity::default()
    })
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
        let identity = identify(Kind::Nes, &path).expect("a game");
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
}
