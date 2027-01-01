# emuforge front end

**Every emuforge core in one lean app.** `emuforge` is the official cross-platform front end for
[emuforge](https://emuforge.org)'s Rust emulator cores, and a live reference implementation for
third-party front ends building on the `forge-c` v0.2 C ABI.

- **Website & downloads:** [emuforge.org/frontend](https://emuforge.org/frontend/)
- **Themes gallery:** [emuforge.org/frontend/themes](https://emuforge.org/frontend/themes/)
- **Full documentation:** [emuforge.org/frontend/docs](https://emuforge.org/frontend/docs/) (and in [`docs/`](docs/README.md))

It runs on **Linux, macOS, Windows, Android, and iOS** from one Rust codebase. On desktop, the app
links zero emulator crates at compile time: it discovers your game folders immediately, downloads
SHA-256-verified Stable `forge-c` cores on demand from emuforge's hub, hot-loads them without
restarting, and keeps battery saves and savestates compatible with each standalone emulator.

## Supported systems

No emuforge core requires a console BIOS or firmware dump. This table is generated directly from
[`src/cores.rs`](src/cores.rs) by `python3 tools/gen-docs-tables.py`:

<!-- BEGIN:SYSTEMS_TABLE -->
| System | Folder | Core | Form factor | Supported extensions |
|---|---|---|---|---|
| NES / Famicom | `nes` | [nesemu](https://github.com/emuforge/nesemu) | Console | `.nes`, `.fds`, `.qd`, `.zip` |
| Super Nintendo | `snes` | [snesemu](https://github.com/emuforge/snesemu) | Console | `.sfc`, `.smc`, `.zip` |
| Mega Drive, Mega CD & 32X | `md` | [mdemu](https://github.com/emuforge/mdemu) | Console | `.md`, `.gen`, `.smd`, `.bin`, `.32x`, `.cue`, `.chd`, `.m3u`, `.zip` |
| Nintendo 64 | `n64` | [n64emu](https://github.com/emuforge/n64emu) | Console | `.z64`, `.n64`, `.v64`, `.zip` |
| Xbox | `xbox` | [xbemu](https://github.com/emuforge/xbemu) | Console | `.cci`, `.iso`, `.xiso`, `.xbe` |
| PlayStation | `psx` | [ps1emu](https://github.com/emuforge/ps1emu) | Console | `.cue`, `.chd`, `.m3u`, `.exe`, `.zip` |
| PlayStation 2 | `ps2` | [ps2emu](https://github.com/emuforge/ps2emu) | Console | `.iso`, `.cue`, `.chd`, `.elf` |
| Sega Dreamcast | `dc` | [dcemu](https://github.com/emuforge/dcemu) | Console | `.gdi`, `.cdi`, `.chd`, `.cue`, `.iso`, `.zip`, `.elf`, `.bin` |
| Nintendo GameCube | `gc` | [gcemu](https://github.com/emuforge/gcemu) | Console | `.rvz`, `.wia`, `.iso`, `.gcm`, `.ciso`, `.gcz`, `.dol`, `.elf` |
| Game Boy & Game Boy Color | `gb` | [gbemu](https://github.com/emuforge/gbemu) | Handheld | `.gb`, `.gbc`, `.sgb`, `.zip` |
| Game Boy Advance | `gba` | [gbaemu](https://github.com/emuforge/gbaemu) | Handheld | `.gba`, `.zip` |
| Nintendo DS | `nds` | [dsemu](https://github.com/emuforge/dsemu) | Handheld | `.nds`, `.zip` |
| Master System & Game Gear | `sms` | [msemu](https://github.com/emuforge/msemu) | Console | `.sms`, `.gg`, `.zip` |
| SG-1000 & SC-3000 | `sg1000` | [sgemu](https://github.com/emuforge/sgemu) | Console | `.sg`, `.sc`, `.zip` |
| PC Engine / TurboGrafx-16 | `pcengine` | [pcemu](https://github.com/emuforge/pcemu) | Console | `.pce`, `.sgx`, `.cue`, `.chd`, `.m3u`, `.zip` |
| Neo Geo AES / MVS / CD | `neogeo` | [ngemu](https://github.com/emuforge/ngemu) | Console | `.neo`, `.cue`, `.chd`, `.zip` |
| Neo Geo Pocket & Color | `ngp` | [ngpemu](https://github.com/emuforge/ngpemu) | Handheld | `.ngp`, `.ngc`, `.npc`, `.zip` |
| WonderSwan & Color | `wonderswan` | [wsemu](https://github.com/emuforge/wsemu) | Handheld | `.ws`, `.wsc`, `.zip` |
| Atari Lynx | `lynx` | [lynxemu](https://github.com/emuforge/lynxemu) | Handheld | `.lnx`, `.lyx`, `.o`, `.zip` |
| Atari 2600 / 5200 / 7800 | `atari2600` | [at00emu](https://github.com/emuforge/at00emu) | Console | `.a26`, `.a52`, `.a78`, `.bin`, `.rom`, `.zip` |
| ColecoVision | `colecovision` | [cvemu](https://github.com/emuforge/cvemu) | Console | `.col`, `.rom`, `.bin`, `.zip` |
| Intellivision | `intellivision` | [ivemu](https://github.com/emuforge/ivemu) | Console | `.int`, `.bin`, `.rom`, `.zip` |
| Odyssey 2 / Videopac | `odyssey2` | [odemu](https://github.com/emuforge/odemu) | Console | `.bin`, `.rom`, `.zip` |
| Vectrex | `vectrex` | [vexemu](https://github.com/emuforge/vexemu) | Handheld | `.vec`, `.bin`, `.gam`, `.zip` |
| Arcade | `arcade` | [cabemu](https://github.com/emuforge/cabemu) | Console | `.zip` |
| Nintendo Switch 2 | `nx2` | [nx2emu](https://github.com/emuforge/nx2emu) | Handheld | `.nx`, `.nup` |
<!-- END:SYSTEMS_TABLE -->

On Linux, macOS, and Windows, you can also point `emuforge` at an existing directory of third-party
libretro cores (`emuforge --libretro /path/to/cores` or **Settings -> Cores**). See
[Supported systems and cores](docs/systems.md) for details.

## Highlights

- **Four switchable themes, 16 languages & Mobile Mode:** switch live between **DECK** (10-foot
  handheld and couch shell), **KART** (cartridge rack and PVM monitor bay), **FOLIO** (editorial
  museum archive), and **FORGE-01** (industrial command deck) across Dark, Light, Custom, and all
  26 official emulator palettes, localized across 16 languages (with bundled Noto Sans CJK subset)
  plus ambient Hero backdrops and portrait/landscape touch bezels. People and their agents are
  welcome to add new themes and features.
- **As lean as our emulators:** hardware-accelerated 2D GPU rendering with smooth settle-to-zero
  animations and automatic CPU/software fallback (`--cpu` or `EMUFORGE_SOFTWARE_UI=1`). Nothing
  redraws while nothing changes, keeping idle CPU near zero even with large SQLite-backed libraries.
- **Works with any input:** gamepad-first navigation (including an on-screen keyboard and
  customizable **Frontend Navigation** bindings), keyboard, mouse, and touch, with per-platform and
  per-game controller remapping on real console SVG diagrams and an in-game pause menu with
  savestate thumbnails.
- **Your own server, disc streaming, and friends in it:** paired with an
  [emuserver](https://github.com/emuforge/emuserver) via two-level Profile Keys and scoped App Keys
  (with HTTPS self-signed SHA-256 certificate pinning and Kids profiles), the app either plays your
  server library **locally** (streaming optical discs on demand in 256 KiB HTTP Range blocks with a
  sparse local cache) or **streams** games running on the server over WebSockets or low-latency
  WebTransport (QUIC/UDP + FEC), including 4-player co-op rooms with webcams, voices, and chat
  ([how](docs/using.md#connecting-to-emuserver)).
- **Built-in docs viewer & flexible core channels:** browse documentation for every emuforge
  emulator inside **Settings -> Docs**, and switch desktop cores live between **Own Build**
  (`own-cores/`), **Stable**, and **Nightly** with stage-and-probe safety and automatic on-disk
  refresh.
- **Offline-first metadata & artwork:** optional lookups from emuforge's hub, REG-Vault, Hasheous,
  and SteamGridDB (personal API key), cached locally in `library.sqlite` and completely silent when
  offline (`online = off`).
- **Built for integrators & testing:** shares saves with standalone emulators, exposes `--control`
  JSON sockets for external tools, and includes a headless `--agent` NDJSON UI test harness.
  Release showcase screenshots are captured automatically from open-source homebrew in
  [emuforge/homebrew](https://github.com/emuforge/homebrew).

## Quick start

Pre-built packages for Linux (`tar.gz` and `AppImage`, x86_64 and arm64), macOS (universal `.app`),
Windows (x86_64 `.zip`), Android (`.apk`), and iOS (`.ipa`) are published on
[GitHub Releases](https://github.com/emuforge/frontend/releases) and
[emuforge.org/frontend](https://emuforge.org/frontend/).

```sh
emuforge --folder "nes=/path/to/nes" --folder "snes=/path/to/snes"
emuforge --cpu               # force software UI rendering
emuforge --install-desktop   # Linux: install .desktop entry and icon
emuforge --help
```

See [Getting started and using](docs/using.md), [Themes and layouts](docs/themes.md),
[Controls and touch overlay](docs/controls.md), [Library, metadata and artwork](docs/library.md),
and [Saves and savestates](docs/saves.md) for the complete player guide.

## Building from source

Desktop builds depend only on Rust (pinned in [`rust-toolchain.toml`](rust-toolchain.toml)) and
system audio/input libraries (`libasound2-dev` and `libudev-dev` on Debian/Ubuntu). No emulator
repositories need to be cloned locally.

```sh
cargo build --release
cargo test --locked
python3 tools/gen-docs-tables.py --check
```

For headless UI verification with `--agent`, Android/iOS packaging, and `forge-c` integrator guides,
see [Development and testing](docs/development.md),
[Architecture and performance](docs/architecture.md), and
[Integrating emuforge cores](docs/integrating.md).

## License & credits

The `emuforge` front end source code and desktop binaries (which dynamically load cores over
`forge-c`) are licensed under **MPL-2.0** ([`Cargo.toml`](Cargo.toml)). Mobile bundles (Android APK
and iOS IPA) include pre-built emuforge cores alongside the app, and each bundled core retains its
own license (including GPL-3.0-only for `mdemu`; see [`COPYING`](COPYING),
[`ATTRIBUTION.md`](ATTRIBUTION.md), and each emulator repository's `ATTRIBUTION.md`).

People and their AI agents build and maintain emuforge together via
[emuforge/harness](https://github.com/emuforge/harness).
