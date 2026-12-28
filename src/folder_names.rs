//! **What a system's folder can be called.** Libraries are laid out for many front ends, and each
//! has its own names: ES-DE, Batocera and RetroBat, RomM, iiSU, No-Intro and Redump, and what
//! people write themselves. A player's folders are found by any of these, and several folders can
//! be one system's ("genesis", "segacd" and "sega32x").
//!
//! A name is compared by its letters and digits alone ("Mega-CD", "mega cd" and "MegaCD" are one),
//! without what is in brackets. The maker before it, a region after it and "ROMs" may be there.
//!
//! A Neo Geo game of the arcade and one of the console are the same file, which two emulators
//! play. The folder says which: ngemu has those in a Neo Geo's own folder, and cabemu those in an
//! arcade's.

/// The names of each system's folders, by its folder in [`crate::SYSTEMS`].
pub const FOLDER_NAMES: [(&str, &[&str]); 26] = [
    (
        "nes",
        &[
            "nes",
            "fc",
            "famicom",
            "fds",
            "nesfds",
            "famicomdisksystem",
            "familycomputer",
            "familycomputerdisksystem",
            "nintendoentertainmentsystem",
            "nintendoentertainmentsystemfamilycomputer",
            "neshd",
            "nesh",
        ],
    ),
    (
        "snes",
        &[
            "snes",
            "sfc",
            "sfam",
            "supernes",
            "supernintendo",
            "superfamicom",
            "superfamily",
            "supernintendoentertainmentsystem",
            "snesmsu1",
            "snesmsu",
            "msu1",
            "sneshd",
            "satellaview",
            "bsx",
            "sufami",
            "sufamiturbo",
        ],
    ),
    (
        "md",
        &[
            "md",
            "megadrive",
            "genesis",
            "gen",
            "megadrivegenesis",
            "genesismegadrive",
            "smd",
            "megadrivemsu",
            "msumd",
            "mdmsu",
            "genesismsu",
            "segacd",
            "megacd",
            "mcd",
            "scd",
            "mdcd",
            "megacdsegacd",
            "segacdmegacd",
            "sega32x",
            "sega32",
            "32x",
            "md32x",
            "megadrive32x",
            "genesis32x",
            "segacd32",
            "segacd32x",
            "megacd32x",
        ],
    ),
    ("n64", &["n64", "nintendo64", "64", "n64dd", "64dd", "nintendo64dd"]),
    ("xbox", &["xbox", "ogxbox", "xboxog", "originalxbox", "xboxoriginal", "xboxclassic"]),
    ("psx", &["psx", "ps1", "ps", "psone", "playstation", "playstation1"]),
    ("ps2", &["ps2", "playstation2", "sonyplaystation2"]),
    ("dc", &["dc", "dreamcast", "segadreamcast", "dcemu"]),
    ("gc", &["gc", "gamecube", "ngc", "nintendogamecube", "gcemu"]),
    (
        "gb",
        &[
            "gb",
            "gameboy",
            "gbc",
            "gameboycolor",
            "gameboycolour",
            "gbgbc",
            "gameboygameboycolor",
            "sgb",
            "supergameboy",
            "gb2players",
            "gbc2players",
            "dmg",
            "cgb",
        ],
    ),
    ("gba", &["gba", "gameboyadvance", "gba2players", "agb"]),
    ("nds", &["nds", "ds", "nintendods"]),
    (
        "sms",
        &[
            "sms",
            "mastersystem",
            "markiii",
            "mark3",
            "mastersystemmarkiii",
            "segamarkiii",
            "gg",
            "gamegear",
            "smsgg",
            "mastersystemgamegear",
        ],
    ),
    ("sg1000", &["sg1000", "sc3000", "sg1000sc3000", "sc3000sg1000", "sg1000ii"]),
    (
        "pcengine",
        &[
            "pcengine",
            "pce",
            "tg16",
            "tgx16",
            "turbografx16",
            "turbografx",
            "turbografix16",
            "pcengineturbografx16",
            "turbografx16pcengine",
            "pcenginecd",
            "pcecd",
            "tgcd",
            "tg16cd",
            "turbografxcd",
            "turbografx16cd",
            "pcenginecdturbografxcd",
            "turbografxcdpcenginecd",
            "pcengineduo",
            "turboduo",
            "cdrom2",
            "pcenginecdrom2",
            "supercdrom2",
            "supergrafx",
            "sgx",
            "pcenginesupergrafx",
        ],
    ),
    (
        "neogeo",
        &[
            "neogeo",
            "neogeoaes",
            "neogeomvs",
            "neogeoaesmvs",
            "neogeomvsaes",
            "aes",
            "mvs",
            "neogeocd",
            "neogeocdz",
            "ngcd",
        ],
    ),
    (
        "ngp",
        &[
            "ngp",
            "ngpc",
            "neogeopocket",
            "neogeopocketcolor",
            "neogeopocketcolour",
            "neogeopocketneogeopocketcolor",
        ],
    ),
    (
        "wonderswan",
        &["wonderswan", "ws", "wswan", "wonderswancolor", "wonderswancolour", "wsc", "wswanc"],
    ),
    ("lynx", &["lynx", "atarilynx"]),
    (
        "atari2600",
        &[
            "atari2600",
            "2600",
            "a2600",
            "a26",
            "atarivcs",
            "atari5200",
            "5200",
            "a5200",
            "a52",
            "atari7800",
            "7800",
            "a7800",
            "a78",
            "atari7800prosystem",
        ],
    ),
    ("colecovision", &["colecovision", "coleco", "cv"]),
    ("intellivision", &["intellivision", "intv"]),
    (
        "odyssey2",
        &[
            "odyssey2",
            "o2",
            "videopac",
            "videopacg7000",
            "odyssey2videopac",
            "videopacplus",
            "videopacg7400",
            "odyssey2videopacg7000",
        ],
    ),
    ("vectrex", &["vectrex"]),
    (
        "arcade",
        &[
            "arcade",
            "cabemu",
            "mame",
            "hbmame",
            "advmame",
            "fbneo",
            "fbn",
            "fba",
            "fbalpha",
            "finalburn",
            "finalburnneo",
            "finalburnalpha",
            "cps",
            "cps1",
            "cps2",
            "cps3",
            "capcomplaysystem",
            "capcomplaysystem1",
            "capcomplaysystemi",
            "capcomplaysystem2",
            "capcomplaysystemii",
            "capcomplaysystem3",
            "capcomplaysystemiii",
            "consolearcade",
            "model1",
            "system16",
            "system18",
            "system32",
            "namco22",
        ],
    ),
    ("nx2", &["nx2", "nx2emu", "switch2", "nintendoswitch2", "ns2"]),
];

/// Who made it, which can be before its name.
const MAKERS: [&str; 15] = [
    "nintendo",
    "sega",
    "sony",
    "nec",
    "snk",
    "atari",
    "bandai",
    "microsoft",
    "coleco",
    "mattel",
    "magnavox",
    "philips",
    "gce",
    "capcom",
    "hudson",
];

/// What can be after it: a region, as ES-DE ("megadrivejp") and iiSU ("n64u") have it, and what is
/// in it.
const ENDS: [&str; 24] = [
    "roms",
    "rom",
    "games",
    "game",
    "isos",
    "iso",
    "discs",
    "disc",
    "chd",
    "jp",
    "jpn",
    "japan",
    "na",
    "us",
    "usa",
    "eu",
    "eur",
    "europe",
    "pal",
    "ntsc",
    "world",
    "collection",
    "j",
    "u",
];

/// Folders that only have systems' folders in them, as in RomM's `roms/{platform}`, or a maker's.
const HOLDERS: [&str; 12] = [
    "roms",
    "rom",
    "games",
    "consoles",
    "console",
    "handhelds",
    "handheld",
    "library",
    "emulation",
    "cartridges",
    "discs",
    "systems",
];

/// A name by its letters and digits, without what is in brackets.
fn plain(name: &str) -> String {
    let name = name.split(['(', '[']).next().unwrap_or("");
    name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

fn find(name: &str, more: usize) -> Option<&'static str> {
    let of = |(system, names): &(&'static str, &[&str])| names.contains(&name).then_some(*system);
    if let Some(system) = FOLDER_NAMES.iter().find_map(of) {
        return Some(system);
    }
    // "mame2003-plus", "MAME 0.270 ROMs (merged)".
    if name.starts_with("mame") || name.starts_with("fbneo") {
        return Some("arcade");
    }
    if more == 0 {
        return None;
    }
    let without = MAKERS.iter().filter_map(|maker| name.strip_prefix(maker));
    let without = without.chain(ENDS.iter().filter_map(|end| name.strip_suffix(end)));
    without.filter(|left| !left.is_empty()).find_map(|left| find(left, more - 1))
}

/// The system whose games a folder with this name has.
pub fn system_of(name: &str) -> Option<&'static str> {
    find(&plain(name), 3)
}

/// Whether a folder with this name can have systems' folders in it, and no games.
pub fn holds_systems(name: &str) -> bool {
    let name = plain(name);
    HOLDERS.contains(&name.as_str()) || MAKERS.contains(&name.as_str())
}

/// Whether a folder in a system's has a console's own files, and no games.
pub fn is_for_bios(name: &str) -> bool {
    matches!(plain(name).as_str(), "bios" | "bioses" | "firmware")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names in the lists of ES-DE, RomM (with its aliases) and iiSU that are of our systems.
    const LISTS: &str = "nes fds famicom snes snesna snes-msu1 sfc sfam satellaview sufami \
        sufami-turbo genesis megadrive megadrivejp megadrive-msu msu-md msumd segacd megacd \
        megacdjp sega32x sega32xjp sega32xna sega32 segacd32 n64 n64dd 64dd nintendo64 n64j n64u \
        xbox psx ps ps1 psone playstation ps1j ps1u psxj psxu ps2 playstation2 ps2j ps2u dreamcast dc gc ngc gamecube gb gbc gb2players gbc2players gbj gbu \
        gbcj gbcu sgb gameboy gameboycolor gba gbaj gbau gba2players gameboyadvance nds ds \
        nintendods dsj dsu ndsj ndsu mastersystem sms mark3 gamegear sg-1000 sg1000 sc3000 pcengine \
        pcenginecd tg16 tg-cd tgcd turbografx-cd supergrafx neogeo neogeoaes neogeomvs neogeocd \
        neogeocdjp neo-geo-cd ngp ngpc neo-geo-pocket neo-geo-pocket-color wonderswan \
        wonderswancolor wonderswan-color wswan wswanc atarilynx lynx atari2600 atari5200 atari7800 \
        colecovision intellivision odyssey2 odyssey-2 videopac videopacplus videopac-g7400 vectrex \
        arcade mame mame-advmame fbneo fba cps cps1 cps2 cps3 consolearcade model1 system16 \
        system32 system-32 namco22 snesj snesu supernintendo";

    /// Names in the same lists that are of other systems, some of which are close to ours.
    const OTHERS: &str = "3do 3ds n3ds 3dsj adam amiga amigacd32 atari800 atarijaguar \
        atarijaguarcd atarist atarixe atari8bit atomiswave naomi model2 model3 stv saturn saturnjp \
        gamecom gameandwatch wii wiiu virtualboy vc switch ps3 ps4 psp psvita \
        pspj xbox360 xboxone pcfx pc-fx pc88 pc98 pc pico8 ports pokemini megaduck odyssey \
        hyper-neo-geo-64 neo-geo-x sega-pico colecoadam supervision supracan msx msx2 bios emulators \
        steam windows nintendo-dsi new-nintendo-3ds lynx-camputers saves media gamelists";

    #[test]
    fn every_systems_folder_in_the_lists_is_known_and_no_other() {
        for name in LISTS.split_whitespace() {
            let system = system_of(name);
            assert!(system.is_some_and(|s| crate::system(s).is_some()), "{name}: {system:?}");
            assert_eq!(system_of(&name.to_uppercase()), system, "{name}");
        }
        for name in OTHERS.split_whitespace() {
            assert_eq!(system_of(name), None, "{name}");
        }
        for (system, names) in FOLDER_NAMES {
            assert!(crate::system(system).is_some() && names.contains(&system), "{system}");
            for name in names {
                assert_eq!(plain(name), *name);
                assert_eq!(system_of(name), Some(system), "{name} is in two");
            }
        }
    }

    #[test]
    fn the_folder_says_which_emulator_has_a_neo_geo_game() {
        for name in ["neogeo", "NeoGeo", "Neo Geo CD", "neogeocd", "SNK - Neo Geo MVS", "neogeoaes"]
        {
            assert_eq!(system_of(name), Some("neogeo"), "{name}");
        }
        for name in ["arcade", "MAME", "mame", "Mame2003-Plus", "MAME 0.270 ROMs (merged)", "FBNeo"]
        {
            assert_eq!(system_of(name), Some("arcade"), "{name}");
        }
    }

    #[test]
    fn whole_names_and_what_people_write_are_known() {
        for (name, system) in [
            ("Nintendo - Nintendo Entertainment System (Headered)", "nes"),
            ("Nintendo - Family Computer Disk System (FDS)", "nes"),
            ("Nintendo - Super Nintendo Entertainment System", "snes"),
            ("Nintendo - Nintendo 64 (BigEndian)", "n64"),
            ("Nintendo - Game Boy Color", "gb"),
            ("Nintendo - Nintendo DS (Decrypted)", "nds"),
            ("Sega - Mega Drive - Genesis", "md"),
            ("Sega - Mega CD & Sega CD", "md"),
            ("Sega - Mega-CD - Sega CD", "md"),
            ("Sega - 32X", "md"),
            ("Sega - Master System - Mark III", "sms"),
            ("Sega - SG-1000", "sg1000"),
            ("NEC - PC Engine - TurboGrafx-16", "pcengine"),
            ("NEC - PC Engine CD & TurboGrafx CD", "pcengine"),
            ("SNK - NeoGeo Pocket Color", "ngp"),
            ("Sony - PlayStation", "psx"),
            ("Sony - PlayStation 2", "ps2"),
            ("Sega - Dreamcast", "dc"),
            ("Nintendo - GameCube", "gc"),
            ("Nintendo - Switch 2", "nx2"),
            ("Microsoft - Xbox", "xbox"),
            ("Atari - Atari 2600", "atari2600"),
            ("Atari - 7800 (A78)", "atari2600"),
            ("Magnavox - Odyssey 2", "odyssey2"),
            ("Bandai - WonderSwan Color", "wonderswan"),
            ("GCE - Vectrex", "vectrex"),
            ("SNES ROMs", "snes"),
            ("Sega CD (USA)", "md"),
            ("PS1 Games", "psx"),
            ("game_boy_advance", "gba"),
        ] {
            assert_eq!(system_of(name), Some(system), "{name}");
        }
        for name in ["", "bios_dumps", "Sony - PlayStation 3", "Nintendo", "Sega", "roms", "ROMs"] {
            assert_eq!(system_of(name), None, "{name}");
        }
        assert!(holds_systems("ROMs") && holds_systems("Nintendo") && !holds_systems("snes"));
    }
}
