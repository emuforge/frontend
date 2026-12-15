# emuforge front end

**Every emuforge core in one app, with the player's games.** It finds the games in the folders
it is given, knows each one by what is in it, and runs it in its core. Its own menu over a game
(F1, Escape, Back or the gamepad's home button) has the core's settings and controls, and
savestates with their pictures, from what the core gives; its Quit comes back to the games. It
runs on Linux and Android from one code base. `PLAN.md` says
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
- **Four views & four switchable interface styles:** rendered across four live-switchable interface shells in **Settings -> Appearance**: **DECK** (default, 10-foot Big Picture & handheld flow with **Carousel**, **Hero Banner** 16:9 strip, **Big Grid**, and **Couch List**), **KART** (golden-age cartridge rack & arcade cabinet OS with **Rack**, **Marquee**, **Spines**, and **Catalog**, PVM monitor bay, bottom console switch deck, and molded cartridge / optical disc shells), **FOLIO** (editorial museum archive with left Atelier Rail), and **FORGE-01** (neo-retro command deck with 5-LED compatibility meters). A persisted **Mobile Mode** toggle in **Settings -> Appearance** lets desktop and small touch PC users switch into and out of the mobile handheld layout (compact floating top pill bar, persistent bottom navigation bar, and Systems Touch Sheet) at any time. Each style adapts automatically to Dark, Light, Custom, and all 21 official emulator palettes, plus optional **Ambient Hero Backdrops** that tint the background and details headers from the focused game's Hero artwork.
- **Settings** (Start, Space, or "Settings" at the top): each system's folders of games, the
  view that it starts in, the order of regions for a game's usual version, fullscreen, and
  whether games are looked up online. A change applies at once and is kept.
- **The screen stays awake while a game runs,** on the desktop as on Android, and may sleep again
  while the game waits in its menu.
- **What is known of each game:** its box or a picture of our own run on its card, how far it
  gets in our core (from emuforge's compatibility database), and beside the list its
  description, year, developer, genres, players and its emulator's docs. Each comes from a
  provider, and is kept for good ([below](#what-it-asks-online)). A title for adults has no
  pictures, from anywhere. Every game also includes **Edit Metadata...**, **Re-search Metadata...**,
  and **Change Artwork...** (a multi-provider gallery picker for **Cover / Grid**, **Hero Banner**,
  and **Title Logo** supporting SteamGridDB multi-option galleries + game-match switching, cached
  REG-Vault/IGDB/Hub artwork, local image import, and per-slot hide/reset overrides stored safely
  in `meta_player`).
- **GPU-accelerated UI & animations with automatic software fallback:** on hardware OpenGL/GLES and Metal GPUs, the frontend renders all four shells directly via `forge-app`'s instanced 2D GPU pipeline and VRAM texture/glyph caches with smooth GPU-only UI animations (focus mini-zooms, Hero backdrop crossfades, eased glides, and modal pop-ins) that drop timers to zero idle CPU as soon as they settle; on GPU-less systems or software renderers (`llvmpipe`/`swrast`), it falls back automatically to the CPU painter (and `softbuffer` when OpenGL is absent) with animations snapped off immediately. Set `EMUFORGE_SOFTWARE_UI=1` or `EMUFORGE_NO_GL=1` to force the software path for testing.
- **Nothing runs while nothing changes:** the screen is drawn only after a change.

| | Gamepad | Keyboard | Mouse and touch |
|---|---|---|---|
| Move | D-pad, left stick | arrows, W A S D | the wheel, a drag |
| Play | `south` (A) | Enter, Z | a tap, a double click |
| Choose a version | `west` (X) | C | "Versions" |
| Search | `north` (Y) | Ctrl+F, `/`, V | Search |
| Systems | L1, R1 | 1, 2 | a tap on a tab |
| A page up or down | L2, R2 | Page Up, Page Down, Q, E | |
| List or tiles | Select | Tab | |
| Settings | Start | Space | Settings |
| Fullscreen | | F11, Alt+Enter | |

## What it asks online

The games that are about to be seen are looked up, once each, and the answers and the pictures
(made small) are kept in the data folder. **Offline, it shows what it had, and nothing says
so.** With `online = off` in `settings.txt` in the data folder, it sends nothing at all.

| Service | What it is asked | What it gives |
|---|---|---|
| [emuforge's hub](https://emuforge.org/hub/api/v1/emulators.json) | each emulator's list of titles, once a day while its games are seen | how far a game gets in our core, pictures of our runs, the docs |
| [REG-Vault](https://regvault.org) | a cartridge's MD5, or a game's name | descriptions, box art, years, developers, genres, players |
| [Hasheous](https://hasheous.org) | the MD5 of a cartridge that emuforge's lists do not know | the dump's name, regions and year |
| [SteamGridDB API v2](https://www.steamgriddb.com/api/v2) *(optional, personal API key)* | a game's canonical title | static, safe-for-work widescreen Hero banners, transparent title Logos, and uniform 2:3 Grids |

Requests name only the app (`emuforge-frontend/<version>`), and send what is in this table: the
hashes of a game's data and its name, nothing of the player's. Each service has a budget a
day that stays well under what it allows (REG-Vault: 400 of its 1,000, pictures counted), a
pause between requests, and the app waits when a service says so. A large library fills in over
days. Descriptions are REG-Vault's, under its terms: for personal, non-commercial use, and
credited with a link where they are shown.

## Playing

### Folders of games

**Start opens the settings** (Space on a keyboard, or "Settings" at the top). Under **Game
folders**, each system has a row: choose it to see its folders, how many games each has, and
**Add a folder**, **Remove** (X, or C on a keyboard; it asks first, and the files stay where they
are) and **Look again**. The library changes at once, without a restart.

- **On Linux,** Add a folder opens a browser that starts in the home folder. Up and down choose,
  A or Enter opens a folder, left or B goes up, Y shows the places (home, the drives that are
  plugged in, and the whole computer), and X or "Use this folder" chooses the one that is open; it
  says how many of the system's games are right in it. On a keyboard, a path can be typed (from
  `/` or `~`, then Enter), and other text chooses the folder whose name starts with it. A click or
  a tap opens a folder.
- **On Android,** Add a folder opens the system's folder picker. The app keeps its permission to
  read that folder, and nothing else: it asks for no access to all files. Removing the folder gives
  the permission back.
- **Each system also has a folder of its own** in the app's data folder (`games/<system>`), which
  is always looked in: on Android, `Android/data/org.emuforge.frontend/files/games/<system>`.

On Linux, folders can also be given on the command line, once; they are kept the same way:

```sh
emuforge --folder "md=/games/Mega Drive" --folder snes=/games/snes
emuforge                      # from then on
emuforge --help               # the rest
```

### libretro cores, on the desktop

**On Linux, libretro cores play too:** give the app a folder of them once, and it is kept
(`libretro = FOLDER` in `settings.txt`). It is used from the next start.

```sh
emuforge --libretro ~/.config/retroarch/cores
```

- Each `*_libretro.so` with its `.info` beside it is **a second choice for a system of ours**
  (by the `.info`'s `systemid`, or by its name for a core of ours built for libretro), or **a
  system of its own**, with its own folder of games. Ours plays by default.
- **X on a game** shows its versions and the core that plays each; left and right choose another
  core for that game, and Select makes it the core of all of the system's games. The choices are
  kept in `libretro.txt` in the data folder.
- A core keeps its saves and settings in `libretro/<name>_libretro` in the data folder. Its options
  are in the menu over the game, as a core's settings are.
- **Nothing is downloaded, and no core comes with the app.** A core whose `.info` names files of
  the console's maker says so beside its name; the app does not have them and does not ask for
  them. A core that draws with the GPU (OpenGL or Vulkan) is listed, and says that the app does
  not give it the GPU yet. A core that opens files itself is not given a ZIP that it cannot read.
- Android has none of this: its apps do not run code that was loaded from storage.

### The other settings

| Setting | What it does |
|---|---|
| Interface style | live-switchable UI shell (`deck`, `kart`, `folio`, `forge01`); defaults to `deck` |
| Ambient Hero backdrop | washes the background and details header with the highlighted game's Hero artwork (`ambient_hero = on`) |
| View | Hero Showcase (default), List & Details, Box Art Grid, or Compact Table; Select/Tab cycles it too |
| SteamGridDB artwork | optional personal API key in `credentials.toml`, with toggles for Heroes (`sgdb_heroes`), transparent Logos (`sgdb_logos`), and 2:3 Grids (`sgdb_grids`) |
| Usual version | the order of regions: a game is played in the version of the first one that it has, unless another version was played last. A picks a region up, up and down move it, A puts it down |
| Fullscreen | on the desktop; F11 and Alt+Enter change it too, and that is kept |
| Look up games online | names, pictures and facts about games from the network; off looks nothing up |

**They are kept in `settings.txt`** in the data folder (`~/.local/share/emuforge` on Linux): a
line for each, such as `view = tiles`, `online = off` or `folder = snes /games/snes`. A line that
the app does not know is kept. An older version kept the folders in `folders.txt`; it is read
when there is no `settings.txt`, and left as it was.

### Games

A game runs in the same window, with the core's data in its standalone app's folder
(`~/.local/share/mdemu` and so on), so the two share saves and settings. `emuforge --play SYSTEM
GAME` plays one game alone, in the core's own app, with the core's menu.

**The menu over a game** is the front end's: Resume, Save state and Load state (ten slots, each
with its picture), Settings (the console's own first, then the app's), Controls, Reset game and
Quit game. A gamepad moves with the D-pad or the left stick, A chooses, B goes back, left and
right change a value, and Start goes back to the game; the keyboard has the arrows, Enter and
Backspace; a click or a tap chooses. F2, F4, F6, F7, F11 and F12 do what they do in the core's own
app.

**Programs can control the game** that runs, with `emuforge --control`: each game gets a Unix
socket in `$XDG_RUNTIME_DIR/emuforge`, only for the user, which the log names. It takes the same
JSON calls as every core's (save and load a state, change a setting, pause, read where the saves
are...), as [cores and front ends](https://github.com/emuforge/harness/blob/main/guides/frontends.md#the-control-messages)
says.

**Its icon on the window** comes from the desktop's menu: Wayland shows a window's icon only from
an entry of the same app id. `emuforge --install-desktop` adds one, with its icon, for the
program where it is (`~/.local/share/applications` and `icons`), and every emulator's program has
the same option. A game's window has its emulator's icon.

**On Android,** each core's data (settings, controls, saves, savestates) is in its own folder in
the app's folder (`Android/data/org.emuforge.frontend/files/<core>`), and the log of the last run
is `log.txt`. Back on the games closes the app; in the settings, it goes back a page; in a game,
Back opens the menu over it.

## Building

**It is an alpha.** Every commit to `main` has a pre-release with the Linux packages
(`emuforge-<commit>-x86_64-linux-glibc.tar.gz` and `.AppImage`, which run on glibc 2.28 and later)
and the Android APK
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

### Headless agent UI interface (`--agent`)

For rapid UI development and automated verification across all shells (`DECK`, `KART`, `FOLIO`,
`FORGE-01`), Settings, mobile mode, and the in-game pause menu, run `emuforge --agent` with a
dedicated `--data-dir`:

```sh
emuforge --data-dir /tmp/ui-check --roms /path/to/test-roms --agent
```

It speaks line-delimited JSON on stdin/stdout (`forge_app::agent::AgentHost` + `src/inspect.rs`):

- Drives all four input methods (gamepad, keyboard, mouse, touch) plus real core launching and
  in-game pause menu navigation without needing a display server.
- Returns semantic element trees (`@e1..@eN`), ASCII spatial block layout grids, screen
  real-estate coverage and dead zones, geometric gamepad directional focus deltas (`focus_delta`),
  multi-viewport matrices (`audit_matrix`), and structural lints (`modal_cutoff`, `osk_collision`,
  `small_touch_target`, `insets_collision`, `hit_overlap`, `text_clipped`, `low_contrast`).
- Exposes `render_png` (both raw pixels and `annotate: true` debug overlays) whenever visual
  inspection is needed.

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
  a port of **paraLLEl-RDP** by **Hans-Kristian Arntzen (Themaister)**, its RSP of **ares'** by
  **Near, Giovanni Bajo, invertego** and others, and the 6105 chip's answer of **X-Scale's**
  algorithm: [n64emu's credits](https://github.com/emuforge/n64emu/blob/main/ATTRIBUTION.md).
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

People and their AI agents wrote it together, as everything in emuforge is made
([the harness](https://github.com/emuforge/harness)).
