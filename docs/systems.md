# Supported systems and cores

emuforge includes a built-in catalog of all official emuforge systems so ROM folders are discovered
immediately on first launch before any core is downloaded. On desktop, cores are downloaded
automatically on demand from `https://emuforge.org/hub/api/v1/manifest.json` with SHA-256
verification.

This table is generated directly from [`src/cores.rs`](../src/cores.rs) by
`python3 tools/gen-docs-tables.py`:

<!-- BEGIN:SYSTEMS_TABLE -->
| System | Folder | Core | Form factor | Supported extensions |
|---|---|---|---|---|
| NES / Famicom | `nes` | [nesemu](https://emuforge.org/emulators/nesemu/) | Console | `.nes`, `.fds`, `.qd`, `.zip` |
| Super Nintendo | `snes` | [snesemu](https://emuforge.org/emulators/snesemu/) | Console | `.sfc`, `.smc`, `.zip` |
| Mega Drive, Mega CD & 32X | `md` | [mdemu](https://emuforge.org/emulators/mdemu/) | Console | `.md`, `.gen`, `.smd`, `.bin`, `.32x`, `.cue`, `.chd`, `.m3u`, `.zip` |
| Nintendo 64 | `n64` | [n64emu](https://emuforge.org/emulators/n64emu/) | Console | `.z64`, `.n64`, `.v64`, `.zip` |
| Xbox | `xbox` | [xbemu](https://emuforge.org/emulators/xbemu/) | Console | `.cci`, `.iso`, `.xiso`, `.xbe` |
| PlayStation | `psx` | [ps1emu](https://emuforge.org/emulators/ps1emu/) | Console | `.cue`, `.chd`, `.m3u`, `.exe`, `.zip` |
| PlayStation 2 | `ps2` | [ps2emu](https://emuforge.org/emulators/ps2emu/) | Console | `.iso`, `.cue`, `.chd`, `.elf` |
| Sega Dreamcast | `dc` | [dcemu](https://emuforge.org/emulators/dcemu/) | Console | `.gdi`, `.cdi`, `.chd`, `.cue`, `.iso`, `.zip`, `.elf`, `.bin` |
| Nintendo GameCube | `gc` | [gcemu](https://emuforge.org/emulators/gcemu/) | Console | `.rvz`, `.wia`, `.iso`, `.gcm`, `.ciso`, `.gcz`, `.dol`, `.elf` |
| Game Boy & Game Boy Color | `gb` | [gbemu](https://emuforge.org/emulators/gbemu/) | Handheld | `.gb`, `.gbc`, `.sgb`, `.zip` |
| Game Boy Advance | `gba` | [gbaemu](https://emuforge.org/emulators/gbaemu/) | Handheld | `.gba`, `.zip` |
| Nintendo DS | `nds` | [dsemu](https://emuforge.org/emulators/dsemu/) | Handheld | `.nds`, `.zip` |
| Master System & Game Gear | `sms` | [msemu](https://emuforge.org/emulators/msemu/) | Console | `.sms`, `.gg`, `.zip` |
| SG-1000 & SC-3000 | `sg1000` | [sgemu](https://emuforge.org/emulators/sgemu/) | Console | `.sg`, `.sc`, `.zip` |
| PC Engine / TurboGrafx-16 | `pcengine` | [pcemu](https://emuforge.org/emulators/pcemu/) | Console | `.pce`, `.sgx`, `.cue`, `.chd`, `.m3u`, `.zip` |
| Neo Geo AES / MVS / CD | `neogeo` | [ngemu](https://emuforge.org/emulators/ngemu/) | Console | `.neo`, `.cue`, `.chd`, `.zip` |
| Neo Geo Pocket & Color | `ngp` | [ngpemu](https://emuforge.org/emulators/ngpemu/) | Handheld | `.ngp`, `.ngc`, `.npc`, `.zip` |
| WonderSwan & Color | `wonderswan` | [wsemu](https://emuforge.org/emulators/wsemu/) | Handheld | `.ws`, `.wsc`, `.zip` |
| Atari Lynx | `lynx` | [lynxemu](https://emuforge.org/emulators/lynxemu/) | Handheld | `.lnx`, `.lyx`, `.o`, `.zip` |
| Atari 2600 / 5200 / 7800 | `atari2600` | [at00emu](https://emuforge.org/emulators/at00emu/) | Console | `.a26`, `.a52`, `.a78`, `.bin`, `.rom`, `.zip` |
| ColecoVision | `colecovision` | [cvemu](https://emuforge.org/emulators/cvemu/) | Console | `.col`, `.rom`, `.bin`, `.zip` |
| Intellivision | `intellivision` | [ivemu](https://emuforge.org/emulators/ivemu/) | Console | `.int`, `.bin`, `.rom`, `.zip` |
| Odyssey 2 / Videopac | `odyssey2` | [odemu](https://emuforge.org/emulators/odemu/) | Console | `.bin`, `.rom`, `.zip` |
| Vectrex | `vectrex` | [vexemu](https://emuforge.org/emulators/vexemu/) | Handheld | `.vec`, `.bin`, `.gam`, `.zip` |
| Arcade | `arcade` | [cabemu](https://emuforge.org/emulators/cabemu/) | Console | `.zip` |
| Nintendo Switch 2 | `nx2` | [nx2emu](https://emuforge.org/emulators/nx2emu/) | Handheld | `.nx`, `.nup` |
<!-- END:SYSTEMS_TABLE -->

## What a system's folder can be called

A folder of games that is laid out for ES-DE, Batocera, RetroBat, RomM or iiSU, or with the names of
No-Intro and Redump, is found as it is. Several folders can be one system's: `genesis`, `segacd` and
`sega32x` are all mdemu's.

- **Only letters and digits count:** `Mega-CD`, `mega cd` and `MegaCD` are the same, and so is a name
  with its maker, a region or "ROMs": `Sega - Mega Drive - Genesis`, `megadrivejp`, `SNES ROMs`.
- **Where they can be:** in the folder that you give, in its `roms` (`roms/snes`), in a maker's
  (`Nintendo/SNES`), or with a `roms` of their own (`snes/roms`). `bios` folders are left out.
- **A game can have its own folder:** `segacd/Some Game (USA)/Some Game.cue` is one game, and the
  tracks beside it are not listed.
- **Neo Geo games are played by two emulators.** Sets such as `wjammers.zip` are ngemu's in a Neo
  Geo's own folder (`neogeo`, `neogeocd`, `neogeoaes`, `neogeomvs`), and cabemu's in an arcade's
  (`arcade`, `mame`, `fbneo` and so on).

<!-- BEGIN:FOLDERS_TABLE -->
| Folder | Also found as |
|---|---|
| `nes` | `fc`, `famicom`, `fds`, `nesfds`, `famicomdisksystem`, `familycomputer`, `familycomputerdisksystem`, `nintendoentertainmentsystem`, `nintendoentertainmentsystemfamilycomputer`, `neshd`, `nesh` |
| `snes` | `sfc`, `sfam`, `supernes`, `supernintendo`, `superfamicom`, `superfamily`, `supernintendoentertainmentsystem`, `snesmsu1`, `snesmsu`, `msu1`, `sneshd`, `satellaview`, `bsx`, `sufami`, `sufamiturbo` |
| `md` | `megadrive`, `genesis`, `gen`, `megadrivegenesis`, `genesismegadrive`, `smd`, `megadrivemsu`, `msumd`, `mdmsu`, `genesismsu`, `segacd`, `megacd`, `mcd`, `scd`, `mdcd`, `megacdsegacd`, `segacdmegacd`, `sega32x`, `sega32`, `32x`, `md32x`, `megadrive32x`, `genesis32x`, `segacd32`, `segacd32x`, `megacd32x` |
| `n64` | `nintendo64`, `64`, `n64dd`, `64dd`, `nintendo64dd` |
| `xbox` | `ogxbox`, `xboxog`, `originalxbox`, `xboxoriginal`, `xboxclassic` |
| `psx` | `ps1`, `ps`, `psone`, `playstation`, `playstation1` |
| `ps2` | `playstation2`, `sonyplaystation2` |
| `dc` | `dreamcast`, `segadreamcast`, `dcemu` |
| `gc` | `gamecube`, `ngc`, `nintendogamecube`, `gcemu` |
| `gb` | `gameboy`, `gbc`, `gameboycolor`, `gameboycolour`, `gbgbc`, `gameboygameboycolor`, `sgb`, `supergameboy`, `gb2players`, `gbc2players`, `dmg`, `cgb` |
| `gba` | `gameboyadvance`, `gba2players`, `agb` |
| `nds` | `ds`, `nintendods` |
| `sms` | `mastersystem`, `markiii`, `mark3`, `mastersystemmarkiii`, `segamarkiii`, `gg`, `gamegear`, `smsgg`, `mastersystemgamegear` |
| `sg1000` | `sc3000`, `sg1000sc3000`, `sc3000sg1000`, `sg1000ii` |
| `pcengine` | `pce`, `tg16`, `tgx16`, `turbografx16`, `turbografx`, `turbografix16`, `pcengineturbografx16`, `turbografx16pcengine`, `pcenginecd`, `pcecd`, `tgcd`, `tg16cd`, `turbografxcd`, `turbografx16cd`, `pcenginecdturbografxcd`, `turbografxcdpcenginecd`, `pcengineduo`, `turboduo`, `cdrom2`, `pcenginecdrom2`, `supercdrom2`, `supergrafx`, `sgx`, `pcenginesupergrafx` |
| `neogeo` | `neogeoaes`, `neogeomvs`, `neogeoaesmvs`, `neogeomvsaes`, `aes`, `mvs`, `neogeocd`, `neogeocdz`, `ngcd` |
| `ngp` | `ngpc`, `neogeopocket`, `neogeopocketcolor`, `neogeopocketcolour`, `neogeopocketneogeopocketcolor` |
| `wonderswan` | `ws`, `wswan`, `wonderswancolor`, `wonderswancolour`, `wsc`, `wswanc` |
| `lynx` | `atarilynx` |
| `atari2600` | `2600`, `a2600`, `a26`, `atarivcs`, `atari5200`, `5200`, `a5200`, `a52`, `atari7800`, `7800`, `a7800`, `a78`, `atari7800prosystem` |
| `colecovision` | `coleco`, `cv` |
| `intellivision` | `intv` |
| `odyssey2` | `o2`, `videopac`, `videopacg7000`, `odyssey2videopac`, `videopacplus`, `videopacg7400`, `odyssey2videopacg7000` |
| `vectrex` | - |
| `arcade` | `cabemu`, `mame`, `hbmame`, `advmame`, `fbneo`, `fbn`, `fba`, `fbalpha`, `finalburn`, `finalburnneo`, `finalburnalpha`, `cps`, `cps1`, `cps2`, `cps3`, `capcomplaysystem`, `capcomplaysystem1`, `capcomplaysystemi`, `capcomplaysystem2`, `capcomplaysystemii`, `capcomplaysystem3`, `capcomplaysystemiii`, `consolearcade`, `model1`, `system16`, `system18`, `system32`, `namco22` |
| `nx2` | `nx2emu`, `switch2`, `nintendoswitch2`, `ns2` |
<!-- END:FOLDERS_TABLE -->

## Optional desktop libretro cores

On Linux, macOS, and Windows, you can also point emuforge at an existing directory of libretro
cores (`emuforge --libretro /path/to/cores` or **Settings -> Cores**):

- Cores whose `.info` `systemid` matches an official emuforge system appear as an alternate core
  choice in the **Versions** menu (official emuforge cores remain the default).
- Cores for other systems appear as their own system tabs with dedicated ROM folders.
- emuforge never downloads third-party libretro cores, BIOS files, or firmware.
