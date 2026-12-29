//! **Hardware subsystems and file format classification** for multi-system emulators.
//!
//! Several emuforge cores emulate a family of related consoles under one emulator binary
//! (for example `at00emu` runs Atari 2600, 5200, and 7800; `mdemu` runs Mega Drive, Sega CD,
//! and Sega 32X; `pcemu` runs PC Engine, PC Engine CD, and SuperGrafx; `gbemu` runs Game Boy,
//! Game Boy Color, and Super Game Boy). This module classifies each library entry into its
//! exact hardware [`Subsystem`] and human-readable [`file_format`] badge (`BIN/CUE`, `CHD`,
//! `ZIP`, `A52`, `GBC`, etc.) using zero-I/O metadata (extension, title catalog, disc flag,
//! and normalized parent folder name) so grouping, sorting by system, and UI badges stay O(1).

use std::borrow::Cow;
use std::path::Path;

use crate::SYSTEMS;
use crate::titles::Title;

/// A hardware subsystem within an emuforge emulator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Subsystem {
    /// Canonical lowercase key (e.g. `"atari5200"`, `"segacd"`, `"sega32x"`, `"gbc"`, `"pcecd"`).
    pub id: &'static str,
    /// Human-readable display name (e.g. `"Atari 5200"`, `"Sega CD"`, `"Game Boy Color"`).
    pub label: &'static str,
    /// Compact badge code for tight chips and cart plates (e.g. `"5200"`, `"SCD"`, `"32X"`, `"GBC"`).
    pub short: &'static str,
    /// Deterministic grouping order within its parent emulator (`0` = primary system, `1..` = add-ons/variants).
    pub order: u8,
}

const ATARI_2600: Subsystem =
    Subsystem { id: "atari2600", label: "Atari 2600", short: "2600", order: 0 };
const ATARI_5200: Subsystem =
    Subsystem { id: "atari5200", label: "Atari 5200", short: "5200", order: 1 };
const ATARI_7800: Subsystem =
    Subsystem { id: "atari7800", label: "Atari 7800", short: "7800", order: 2 };
const ATARI_ALL: &[Subsystem] = &[ATARI_2600, ATARI_5200, ATARI_7800];

const MEGA_DRIVE: Subsystem = Subsystem { id: "md", label: "Mega Drive", short: "MD", order: 0 };
const SEGA_CD: Subsystem = Subsystem { id: "segacd", label: "Sega CD", short: "SCD", order: 1 };
const SEGA_32X: Subsystem = Subsystem { id: "sega32x", label: "Sega 32X", short: "32X", order: 2 };
const MD_ALL: &[Subsystem] = &[MEGA_DRIVE, SEGA_CD, SEGA_32X];

const PCE_BASE: Subsystem =
    Subsystem { id: "pcengine", label: "PC Engine", short: "PCE", order: 0 };
const PCE_CD: Subsystem =
    Subsystem { id: "pcecd", label: "PC Engine CD", short: "PCE-CD", order: 1 };
const SUPERGRAFX: Subsystem =
    Subsystem { id: "supergrafx", label: "SuperGrafx", short: "SGX", order: 2 };
const PCE_ALL: &[Subsystem] = &[PCE_BASE, PCE_CD, SUPERGRAFX];

const GAME_BOY: Subsystem = Subsystem { id: "gb", label: "Game Boy", short: "GB", order: 0 };
const GAME_BOY_COLOR: Subsystem =
    Subsystem { id: "gbc", label: "Game Boy Color", short: "GBC", order: 1 };
const SUPER_GAME_BOY: Subsystem =
    Subsystem { id: "sgb", label: "Super Game Boy", short: "SGB", order: 2 };
const GB_ALL: &[Subsystem] = &[GAME_BOY, GAME_BOY_COLOR, SUPER_GAME_BOY];

const MASTER_SYSTEM: Subsystem =
    Subsystem { id: "sms", label: "Master System", short: "SMS", order: 0 };
const GAME_GEAR: Subsystem = Subsystem { id: "gg", label: "Game Gear", short: "GG", order: 1 };
const SMS_ALL: &[Subsystem] = &[MASTER_SYSTEM, GAME_GEAR];

const SG_1000: Subsystem = Subsystem { id: "sg1000", label: "SG-1000", short: "SG-1000", order: 0 };
const SC_3000: Subsystem = Subsystem { id: "sc3000", label: "SC-3000", short: "SC-3000", order: 1 };
const SG_ALL: &[Subsystem] = &[SG_1000, SC_3000];

const NES_BASE: Subsystem = Subsystem { id: "nes", label: "NES", short: "NES", order: 0 };
const FDS: Subsystem =
    Subsystem { id: "fds", label: "Famicom Disk System", short: "FDS", order: 1 };
const NES_ALL: &[Subsystem] = &[NES_BASE, FDS];

const NEO_GEO: Subsystem = Subsystem { id: "neogeo", label: "Neo Geo", short: "MVS/AES", order: 0 };
const NEO_GEO_CD: Subsystem =
    Subsystem { id: "neogeocd", label: "Neo Geo CD", short: "NGCD", order: 1 };
const NEOGEO_ALL: &[Subsystem] = &[NEO_GEO, NEO_GEO_CD];

const NGP_BASE: Subsystem =
    Subsystem { id: "ngp", label: "Neo Geo Pocket", short: "NGP", order: 0 };
const NGP_COLOR: Subsystem =
    Subsystem { id: "ngpc", label: "Neo Geo Pocket Color", short: "NGPC", order: 1 };
const NGP_ALL: &[Subsystem] = &[NGP_BASE, NGP_COLOR];

const WS_BASE: Subsystem = Subsystem { id: "ws", label: "WonderSwan", short: "WS", order: 0 };
const WS_COLOR: Subsystem =
    Subsystem { id: "wsc", label: "WonderSwan Color", short: "WSC", order: 1 };
const WS_ALL: &[Subsystem] = &[WS_BASE, WS_COLOR];

/// Returns all hardware subgroups emulated under `folder`, or an empty slice for single-system
/// emulators.
#[must_use]
pub fn subsystems_of(folder: &str) -> &'static [Subsystem] {
    match folder {
        "atari2600" => ATARI_ALL,
        "md" => MD_ALL,
        "pcengine" => PCE_ALL,
        "gb" => GB_ALL,
        "sms" => SMS_ALL,
        "sg1000" => SG_ALL,
        "nes" => NES_ALL,
        "neogeo" => NEOGEO_ALL,
        "ngp" => NGP_ALL,
        "wonderswan" => WS_ALL,
        _ => &[],
    }
}

/// Whether `folder` represents a multi-system emulator with distinct hardware subgroups.
#[must_use]
pub fn is_multi_system(folder: &str) -> bool {
    !subsystems_of(folder).is_empty()
}

/// Normalizes a folder component into lowercase ASCII letters and digits for subgroup matching.
fn clean_dir_token(name: &str) -> String {
    let base = name.split(['(', '[']).next().unwrap_or(name);
    let mut out = String::with_capacity(base.len());
    for c in base.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        }
    }
    out
}

/// Checks whether any ancestor directory of `path` (up to 3 levels up) matches one of `aliases`.
fn ancestor_matches(path: &Path, aliases: &[&str]) -> bool {
    let mut cur = path.parent();
    for _ in 0..3 {
        let Some(dir) = cur else { break };
        if let Some(name) = dir.file_name().and_then(|n| n.to_str()) {
            let tok = clean_dir_token(name);
            if aliases.iter().any(|&a| tok == a || tok.ends_with(a)) {
                return true;
            }
        }
        cur = dir.parent();
    }
    false
}

/// Classifies one library entry into its exact [`Subsystem`].
#[must_use]
pub fn classify(system: usize, path: &Path, title: Option<Title>, is_disc: bool) -> Subsystem {
    let sys = &SYSTEMS[system];
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    let ext_is = |candidates: &[&str]| candidates.iter().any(|c| ext.eq_ignore_ascii_case(c));
    let cart_ext = ext_is(&["md", "gen", "smd", "32x", "pce", "sgx", "neo"]);
    let disc_ext = (!cart_ext && is_disc) || ext_is(&["cue", "chd", "m3u", "iso"]);
    let tid = title.map_or("", |t| t.id);
    let tname = title.map_or("", |t| t.name);
    let trel = title.map_or("", |t| t.release);

    match sys.folder {
        "atari2600" => {
            if ext_is(&["a78"])
                || tid.ends_with("-7800")
                || tname.contains("(7800)")
                || ancestor_matches(path, &["atari7800", "a7800", "7800", "a78", "7800prosystem"])
            {
                ATARI_7800
            } else if ext_is(&["a52"])
                || tid.ends_with("-5200")
                || tname.contains("(5200)")
                || ancestor_matches(path, &["atari5200", "a5200", "5200", "a52"])
            {
                ATARI_5200
            } else {
                ATARI_2600
            }
        }
        "md" => {
            if ext_is(&["32x"])
                || tid.ends_with("-32x")
                || tname.contains("(32X)")
                || ancestor_matches(
                    path,
                    &[
                        "sega32x",
                        "sega32",
                        "32x",
                        "md32x",
                        "megadrive32x",
                        "genesis32x",
                        "segacd32x",
                        "megacd32x",
                    ],
                )
            {
                SEGA_32X
            } else if disc_ext
                || tid.ends_with("-mega-cd")
                || tname.contains("(Mega CD)")
                || tname.contains("(Sega CD)")
                || ancestor_matches(
                    path,
                    &["segacd", "megacd", "mcd", "scd", "mdcd", "megacdsegacd", "segacdmegacd"],
                )
            {
                SEGA_CD
            } else {
                MEGA_DRIVE
            }
        }
        "pcengine" => {
            if ext_is(&["sgx"])
                || tid.ends_with("-sgx")
                || ancestor_matches(path, &["supergrafx", "sgx", "pcenginesupergrafx"])
            {
                SUPERGRAFX
            } else if disc_ext
                || tid.ends_with("-cd")
                || trel.starts_with("cd-")
                || ancestor_matches(
                    path,
                    &[
                        "pcenginecd",
                        "pcecd",
                        "tgcd",
                        "tg16cd",
                        "turbografxcd",
                        "turbografx16cd",
                        "cdrom2",
                        "supercdrom2",
                        "pcengineduo",
                        "turboduo",
                    ],
                )
            {
                PCE_CD
            } else {
                PCE_BASE
            }
        }
        "gb" => {
            if ext_is(&["gbc"])
                || tid.ends_with("-gbc")
                || tname.contains("(Game Boy Color)")
                || ancestor_matches(path, &["gbc", "gameboycolor", "gameboycolour", "cgb"])
            {
                GAME_BOY_COLOR
            } else if ext_is(&["sgb"]) || ancestor_matches(path, &["sgb", "supergameboy"]) {
                SUPER_GAME_BOY
            } else {
                GAME_BOY
            }
        }
        "sms" => {
            if ext_is(&["gg"])
                || tid.ends_with("-gg")
                || tname.contains("(Game Gear)")
                || ancestor_matches(path, &["gg", "gamegear"])
            {
                GAME_GEAR
            } else {
                MASTER_SYSTEM
            }
        }
        "sg1000" => {
            if ext_is(&["sc"]) || ancestor_matches(path, &["sc3000"]) {
                SC_3000
            } else {
                SG_1000
            }
        }
        "nes" => {
            if ext_is(&["fds", "qd"])
                || trel.starts_with("fds-")
                || trel.contains("-fds-")
                || ancestor_matches(
                    path,
                    &["fds", "nesfds", "famicomdisksystem", "familycomputerdisksystem"],
                )
            {
                FDS
            } else {
                NES_BASE
            }
        }
        "neogeo" => {
            if disc_ext
                || tid.ends_with("-cd")
                || trel.starts_with("cd-")
                || ancestor_matches(path, &["neogeocd", "neogeocdz", "ngcd"])
            {
                NEO_GEO_CD
            } else {
                NEO_GEO
            }
        }
        "ngp" => {
            if ext_is(&["ngc", "npc"])
                || tid.ends_with("-ngpc")
                || tname.contains("(Color)")
                || ancestor_matches(path, &["ngpc", "neogeopocketcolor", "neogeopocketcolour"])
            {
                NGP_COLOR
            } else {
                NGP_BASE
            }
        }
        "wonderswan" => {
            if ext_is(&["wsc"])
                || tid.ends_with("-wsc")
                || tname.contains("(Color)")
                || ancestor_matches(path, &["wsc", "wswanc", "wonderswancolor", "wonderswancolour"])
            {
                WS_COLOR
            } else {
                WS_BASE
            }
        }
        _ => Subsystem {
            id: sys.folder,
            label: sys.label,
            short: crate::home::short_system_code(sys.folder),
            order: 0,
        },
    }
}

/// Human-readable file format badge for `path` so players know what container/image they are
/// running (for example `"BIN/CUE"`, `"CHD"`, `"ZIP"`, `"ISO"`, `"RVZ"`, `"A52"`, `"NX"`).
#[must_use]
pub fn file_format(path: &Path) -> Cow<'static, str> {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return Cow::Borrowed("FILE");
    };
    let known = match ext.to_ascii_lowercase().as_str() {
        "cue" => Some("BIN/CUE"),
        "chd" => Some("CHD"),
        "m3u" => Some("M3U"),
        "zip" => Some("ZIP"),
        "iso" => Some("ISO"),
        "xiso" => Some("XISO"),
        "cci" => Some("CCI"),
        "xbe" => Some("XBE"),
        "gdi" => Some("GDI"),
        "cdi" => Some("CDI"),
        "rvz" => Some("RVZ"),
        "wia" => Some("WIA"),
        "gcm" => Some("GCM"),
        "ciso" => Some("CISO"),
        "gcz" => Some("GCZ"),
        "dol" => Some("DOL"),
        "elf" => Some("ELF"),
        "exe" => Some("EXE"),
        "nx" => Some("NX"),
        "nup" => Some("NUP"),
        "nes" => Some("NES"),
        "fds" => Some("FDS"),
        "qd" => Some("QD"),
        "sfc" => Some("SFC"),
        "smc" => Some("SMC"),
        "md" => Some("MD"),
        "gen" => Some("GEN"),
        "smd" => Some("SMD"),
        "32x" => Some("32X"),
        "z64" => Some("Z64"),
        "v64" => Some("V64"),
        "n64" => Some("N64"),
        "gb" => Some("GB"),
        "gbc" => Some("GBC"),
        "sgb" => Some("SGB"),
        "gba" => Some("GBA"),
        "nds" => Some("NDS"),
        "sms" => Some("SMS"),
        "gg" => Some("GG"),
        "sg" => Some("SG"),
        "sc" => Some("SC"),
        "pce" => Some("PCE"),
        "sgx" => Some("SGX"),
        "neo" => Some("NEO"),
        "ngp" => Some("NGP"),
        "ngc" => Some("NGC"),
        "npc" => Some("NPC"),
        "ws" => Some("WS"),
        "wsc" => Some("WSC"),
        "lnx" => Some("LNX"),
        "lyx" => Some("LYX"),
        "a26" => Some("A26"),
        "a52" => Some("A52"),
        "a78" => Some("A78"),
        "col" => Some("COL"),
        "int" => Some("INT"),
        "vec" => Some("VEC"),
        "gam" => Some("GAM"),
        "bin" => Some("BIN"),
        "rom" => Some("ROM"),
        _ => None,
    };
    match known {
        Some(s) => Cow::Borrowed(s),
        None => Cow::Owned(ext.to_ascii_uppercase()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_all_multi_system_emulators() {
        let sys = |f: &str| crate::system(f).expect(f);

        // at00emu: Atari 2600 / 5200 / 7800
        let atari = sys("atari2600");
        assert_eq!(
            classify(atari, Path::new("/roms/atari2600/Pitfall.a26"), None, false).label,
            "Atari 2600"
        );
        assert_eq!(
            classify(atari, Path::new("/roms/atari5200/Pac-Man.a52"), None, false).label,
            "Atari 5200"
        );
        assert_eq!(
            classify(atari, Path::new("/roms/atari5200/Pac-Man.zip"), None, false).label,
            "Atari 5200"
        );
        assert_eq!(
            classify(atari, Path::new("/roms/atari7800/Centipede.a78"), None, false).label,
            "Atari 7800"
        );

        // mdemu: Mega Drive / Sega CD / Sega 32X
        let md = sys("md");
        assert_eq!(classify(md, Path::new("/roms/md/Sonic.md"), None, false).label, "Mega Drive");
        assert_eq!(
            classify(md, Path::new("/roms/segacd/Sonic CD.chd"), None, true).label,
            "Sega CD"
        );
        assert_eq!(classify(md, Path::new("/roms/md/Sonic CD.cue"), None, false).label, "Sega CD");
        assert_eq!(
            classify(md, Path::new("/roms/sega32x/Knuckles.32x"), None, false).label,
            "Sega 32X"
        );

        // pcemu: PC Engine / PC Engine CD / SuperGrafx
        let pce = sys("pcengine");
        assert_eq!(classify(pce, Path::new("/roms/pce/Bonk.pce"), None, false).label, "PC Engine");
        assert_eq!(
            classify(pce, Path::new("/roms/pcecd/Rondo.chd"), None, true).label,
            "PC Engine CD"
        );
        assert_eq!(
            classify(pce, Path::new("/roms/sgx/Ghouls.sgx"), None, false).label,
            "SuperGrafx"
        );

        // gbemu: Game Boy / Game Boy Color / Super Game Boy
        let gb = sys("gb");
        assert_eq!(classify(gb, Path::new("/roms/gb/Tetris.gb"), None, false).label, "Game Boy");
        assert_eq!(
            classify(gb, Path::new("/roms/gbc/Pokemon Crystal.gbc"), None, false).label,
            "Game Boy Color"
        );
        assert_eq!(
            classify(gb, Path::new("/roms/gbc/Link.zip"), None, false).label,
            "Game Boy Color"
        );
        assert_eq!(
            classify(gb, Path::new("/roms/sgb/Donkey Kong.sgb"), None, false).label,
            "Super Game Boy"
        );

        // msemu: Master System / Game Gear
        let sms = sys("sms");
        assert_eq!(
            classify(sms, Path::new("/roms/sms/Alex Kidd.sms"), None, false).label,
            "Master System"
        );
        assert_eq!(
            classify(sms, Path::new("/roms/gamegear/Shinobi.gg"), None, false).label,
            "Game Gear"
        );

        // nesemu: NES / Famicom Disk System
        let nes = sys("nes");
        assert_eq!(classify(nes, Path::new("/roms/nes/Mario.nes"), None, false).label, "NES");
        assert_eq!(
            classify(nes, Path::new("/roms/fds/Zelda.fds"), None, false).label,
            "Famicom Disk System"
        );

        // ngemu, ngpemu, wsemu, sgemu
        let ng = sys("neogeo");
        assert_eq!(classify(ng, Path::new("/roms/neogeo/mslug.zip"), None, false).label, "Neo Geo");
        assert_eq!(
            classify(ng, Path::new("/roms/neogeocd/mslug.chd"), None, true).label,
            "Neo Geo CD"
        );
        let ngp = sys("ngp");
        assert_eq!(
            classify(ngp, Path::new("/roms/ngpc/Sonic.ngc"), None, false).label,
            "Neo Geo Pocket Color"
        );
        let ws = sys("wonderswan");
        assert_eq!(
            classify(ws, Path::new("/roms/wsc/FF.wsc"), None, false).label,
            "WonderSwan Color"
        );
        let sg = sys("sg1000");
        assert_eq!(classify(sg, Path::new("/roms/sc3000/Basic.sc"), None, false).label, "SC-3000");
    }

    #[test]
    fn formats_known_rom_and_disc_extensions() {
        assert_eq!(file_format(Path::new("Game (USA).cue")), "BIN/CUE");
        assert_eq!(file_format(Path::new("Game (USA).chd")), "CHD");
        assert_eq!(file_format(Path::new("Game (USA).zip")), "ZIP");
        assert_eq!(file_format(Path::new("Game (USA).a52")), "A52");
        assert_eq!(file_format(Path::new("Game (USA).32x")), "32X");
        assert_eq!(file_format(Path::new("Game (USA).nx")), "NX");
        assert_eq!(file_format(Path::new("Game (USA).rvz")), "RVZ");
        assert_eq!(file_format(Path::new("Game (USA).wia")), "WIA");
        assert_eq!(file_format(Path::new("Game (USA).gcm")), "GCM");
        assert_eq!(file_format(Path::new("Game (USA).ciso")), "CISO");
        assert_eq!(file_format(Path::new("Game (USA).gcz")), "GCZ");
        assert_eq!(file_format(Path::new("Game (USA).gbc")), "GBC");
    }
}
