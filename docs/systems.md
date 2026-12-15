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
<!-- END:SYSTEMS_TABLE -->

## Optional desktop libretro cores

On Linux, macOS, and Windows, you can also point emuforge at an existing directory of libretro
cores (`emuforge --libretro /path/to/cores` or **Settings -> Cores**):

- Cores whose `.info` `systemid` matches an official emuforge system appear as an alternate core
  choice in the **Versions** menu (official emuforge cores remain the default).
- Cores for other systems appear as their own system tabs with dedicated ROM folders.
- emuforge never downloads third-party libretro cores, BIOS files, or firmware.
