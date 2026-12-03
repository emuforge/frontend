# emuforge front end

**Every emuforge core in one app, with the player's games.** It finds the games in the folders
it is given, knows each one by what is in it, and runs it in its core. The core's own menu (F1,
Back or the gamepad's home button) has its settings, controls, saves and savestates, and its
Quit comes back to the games. It runs on Linux and Android from one code base. `PLAN.md` says
where it is going, and `NOTES.md` what each step found.

| System | Folder | Core | Files |
|---|---|---|---|
| NES | `nes` | [nesemu](https://github.com/emuforge/nesemu) | `.nes`, `.zip` |
| SNES | `snes` | [snesemu](https://github.com/emuforge/snesemu) | `.sfc`, `.smc`, `.zip` |
| Mega Drive, Mega CD, 32X | `md` | [mdemu](https://github.com/emuforge/mdemu) | `.md`, `.gen`, `.smd`, `.bin`, `.32x`, `.cue`, `.chd`, `.zip` |
| Nintendo 64 | `n64` | [n64emu](https://github.com/emuforge/n64emu) | `.z64`, `.n64`, `.v64`, `.zip` |
| Xbox | `xbox` | [xbemu](https://github.com/emuforge/xbemu) | `.cci`, `.iso`, `.xiso` |

No core needs a BIOS or any other file of a console's maker, so such files are not listed as
games.

## What it does

- **The games** of each system's folders are listed at once, and the folders in them are looked
  in too, three levels down. A disc with its tracks can be in a folder of its own: the tracks
  that a `.cue` names are not games.
- **Each game is known by what is in it**, by a thread of its own while the list is already
  there: a cartridge by the hashes of its data, as its emulator's lab knows it, and a disc by
  what is written at its start (the Mega CD's header, the Xbox's certificate). A game that is in
  the lab's list has the list's name and publisher. What was found is kept in `library.sqlite`,
  so a game is read once.
- **One entry for each game,** with its versions in it: its regions, revisions and other dumps.
  Playing it plays the usual version: the one played last, or else one for the whole world, the
  USA, Europe or Japan, in that order, and a sold game before a prototype or a demo. X (C on the
  keyboard, or a click on "Versions") chooses another.
- **Search,** for a gamepad first: Y opens a keyboard on the screen. With a keyboard, Ctrl+F or
  `/` opens it, and the search is typed. The closest names come first.
- **Two views:** a list, with what is known of the chosen game beside it, and tiles. Each
  system with games has a tab, with its emulator's icon.
- **Nothing runs while nothing changes:** the screen is drawn only after a change.

| | Gamepad | Keyboard | Mouse and touch |
|---|---|---|---|
| Move | D-pad, left stick | arrows, W A S D | the wheel, a drag |
| Play | `south` (A), Start | Enter, Z, Space | a tap, a double click |
| Choose a version | `west` (X) | C | "Versions" |
| Search | `north` (Y) | Ctrl+F, `/`, V | Search |
| Systems | L1, R1 | 1, 2 | a tap on a tab |
| A page up or down | L2, R2 | Page Up, Page Down, Q, E | |
| List or tiles | Select | Tab | |
| Fullscreen | | F11, Alt+Enter | |

## Playing

**On Linux,** give it each system's folders once; they are kept in `folders.txt` in its data
folder (`~/.local/share/emuforge`):

```sh
emuforge --folder "md=/games/Mega Drive" --folder snes=/games/snes
emuforge                      # from then on
emuforge --help               # the rest
```

A game runs in the same window, with the core's data in its standalone app's folder
(`~/.local/share/mdemu` and so on), so the two share saves. `emuforge --play SYSTEM GAME` plays
one game alone.

**Its icon on the window** comes from the desktop's menu: Wayland shows a window's icon only from
an entry of the same app id. `emuforge --install-desktop` adds one, with its icon, for the
program where it is (`~/.local/share/applications` and `icons`), and every emulator's program has
the same option. A game's window has its emulator's icon.

**On Android,** games go in the app's folder on the phone's shared storage, one folder per
system: `Android/data/org.emuforge.frontend/files/games/<folder>`. Each core's data (settings,
controls, saves, savestates) is in its own folder beside `games`, named as the core is
(`nesemu`, ...), and the log of the last run is `log.txt`. Back on the games closes the app; in a
game, Back opens the core's menu.

## Building

**It is an alpha.** Every commit to `main` has a pre-release with the Android APK
(`emuforge-<commit>-arm64-android.apk`), signed with emuforge's key for apps installed by hand.
Install it with `adb install -r`, or open it on the phone. Update it the same way, never by
uninstalling it first: Android deletes the app's folder, games and saves included, with the app.

To build it yourself, it needs forge and the five emulators beside it, at the commits that
`cores` pins (`tools/checkout.sh` checks them out; `./harness sync` lays them out the same way).
On Linux, ALSA's and udev's headers (`libasound2-dev`, `libudev-dev`); for Android, the Android
NDK, `cargo-ndk` and the `aarch64-linux-android` target of the toolchain in
`rust-toolchain.toml`:

```sh
tools/checkout.sh
../xbemu/tools/fetch-deps.sh   # once: xbemu's third-party C sources
cargo build --release          # Linux: target/release/emuforge
../forge/tools/android-apk.sh frontend org.emuforge.frontend emuforge target/android/emuforge.apk
adb install -r target/android/emuforge.apk
```

CI builds it with forge's `release/build-android.sh`, as every emulator's app is built.

**One forge for every core.** The front end takes each emulator at one commit, and builds all of
them against one forge (the `[patch]` in `Cargo.toml`): a core's console, written against one
forge-app, is not the same as another's. A core that still builds against a forge a little
newer than its own pin has survived the drift. `NOTES.md` says what was found on the way.

## Licence

**This build is GPL-3.0-only** (`COPYING`), because it links mdemu, which is GPL-3.0-only.
nesemu and xbemu are GPL-3.0-or-later; snesemu, n64emu and forge are MPL-2.0, which combines
with the GPL; snesemu's app links chips under the GPL-3.0-or-later. That is only this build's
licence: each core keeps its own, and other front ends can combine them differently.

## Credits

Each core's `ATTRIBUTION.md` names everybody whose work it rests on, in full. The people behind
each core are:

- **nesemu** is a port of **Nestopia** (Nestopia JG), by **Martin Freij**, the **Nestopia UE
  contributors** and **Rupert Carmichael**: [nesemu's credits](https://github.com/emuforge/nesemu/blob/main/ATTRIBUTION.md).
- **snesemu** is our own, from public documentation: above all **fullsnes** by **Martin Korth
  (nocash)**, the **Super Famicom Development Wiki** (from **anomie's** documents), the
  **SNESdev Wiki**, and others. The SPC7110's decompression is a port of **neviksti's** code. Its
  apps have the DSP-1 to DSP-4 and ST010 chips of **StackBlender** (snes-nec-gpl):
  [snesemu's credits](https://github.com/emuforge/snesemu/blob/main/ATTRIBUTION.md).
- **mdemu** is a port of **jgenesis** by **jsgroth** and its other authors; its boot code for the
  Mega CD and the 32X is its own: [mdemu's credits](https://github.com/emuforge/mdemu/blob/main/ATTRIBUTION.md).
- **n64emu** is our own, from **n64brew.dev** and **NEC's** VR4300 manual, among others. Its RDP is
  a port of **paraLLEl-RDP** by **Hans-Kristian Arntzen (Themaister)**, and its RSP of **ares'** by
  **Near, Giovanni Bajo, invertego** and others: [n64emu's credits](https://github.com/emuforge/n64emu/blob/main/ATTRIBUTION.md).
- **xbemu** is written from **xbased**, which comes from **hakuX** and **xemu** (with **QEMU** and
  **Hatari**'s DSP56300): [xbemu's credits](https://github.com/emuforge/xbemu/blob/main/ATTRIBUTION.md).
- **forge** (MPL-2.0) is the app, the cores' menu and the front end's window. The menu's font is
  from `font8x8` by **Daniel Hepper**, in the public domain.
- **The logos** are emuforge's and each emulator's own (their `assets/logo/`); `tools/logos.sh`
  draws the front end's to PNG files with **resvg**.
- **The front end's text** is in **Noto Sans**, by **Google**, under the SIL Open Font License
  1.1 (`assets/fonts/OFL.txt`). Its library file is **SQLite**'s, in the public domain.

They have no part in emuforge: please report problems here, and not to them.

## How it was made

People and AI agents (Claude) wrote it together, as everything in emuforge is made
([the harness](https://github.com/emuforge/harness)).
