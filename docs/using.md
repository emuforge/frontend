# Getting started and using

emuforge is designed so you only need your own game files. No console BIOS, firmware, or manual
core unpacking is required for any official emuforge system.

## First launch and adding ROM folders

1. Open **Settings** (`Start` on a gamepad, `Space` on a keyboard, or the **Settings** button in
   the toolbar).
2. Open **Library** and choose **Add ROM Folder** for either an organized multi-console directory
   (containing per-system subfolders such as `nes/`, `snes/`, `md/`, `n64/`, `psx/`) or a direct
   per-console folder (such as `cdgames/psx`, `roms/nes`, a subfolder inside a console folder like
   `psx/RPGs`, or a folder with unambiguous console ROM extensions).
3. emuforge scans up to three directory levels deep, recognizes standard ES-DE and No-Intro folder
   aliases automatically, hides helper files such as individual `.bin` tracks referenced by a
   `.cue` sheet, and identifies clean retail filenames instantly before deep-scanning unmatched,
   non-retail, disc, or arcade files in the background with a live progress strip. Use **Identify
   Game...** on any title to match or deep-scan a file manually, or toggle **Hide Unidentified
   Games** (off by default) in **Settings -> Library**.
4. Select **Scan Missing Title Metadata** in **Settings -> Library**, on any per-system folder
   page, or in **Settings -> Metadata** to fetch missing box art and descriptions for a system or
   your whole library. A strip at the top shows how far it is, and why, if it stops early.

On desktop, you can also pass folders once on the command line; they are saved to `settings.txt`:

```sh
emuforge --roms ~/Roms
emuforge --folder "md=/games/Mega Drive" --folder snes=/games/snes
```

On Android, adding a folder opens the system Storage Access Framework picker and requests access
only to that folder. Each system also checks `<data_dir>/games/<system>` automatically.

## Automatic core downloads and updates

Desktop builds link zero emulator crates at compile time:

- Whenever games are found for an official system, emuforge reads
  `https://emuforge.org/hub/api/v1/manifest.json`, downloads the matching platform core archive,
  verifies its SHA-256 checksum, stages and probes the new library before replacing any working
  build, and hot-loads it without restarting (bypassing Unix `dlopen` pathname caches when updating
  a library in place).
- Official cores default to the **Stable** release channel (falling back to **Nightly** only when a
  system has no stable tag yet). You can also drop locally compiled `forge-c` cores into
  `<data_dir>/own-cores/` (or point `EMUFORGE_CORES_DIR` at a folder). Switch any installed system
  live between **Own Build** (when present on disk), **Stable**, and **Nightly** in **Settings ->
  Cores** without restarting: active Own Builds are never overwritten by background hub updates.
- Opening **Settings -> Cores** automatically reconciles on-disk cores without a network request;
  use **Refresh** to rescan local core folders on demand or **Check for Updates** to query the hub
  manifest. Both **Cores** and **Core Settings** are sorted alphabetically.
- Background progress notifications for library rescans, deep hash identification, artwork/metadata
  ingestion, and core updates remain visible inside **Settings** just like on the main library
  screen.
- On Android and iOS, platform restrictions disallow downloading executable libraries at runtime,
  so official cores are packaged with the app build and the **Cores** settings tab is hidden on
  mobile platforms.

## Language and localization

emuforge is localized across **16 languages** (`en`, `es`, `pt`, `fr`, `de`, `it`, `nl`, `pl`,
`ru`, `tr`, `vi`, `da`, `ja`, `zh-CN`, `zh-TW`, `ko`) with a compact bundled Noto Sans CJK fallback
font. By default **Settings -> Appearance -> Language** is set to **Auto (System)** to follow your
OS locale; you can switch languages live at any time without restarting.

## Navigation and shortcuts

| Action | Gamepad | Keyboard | Mouse / Touch |
|---|---|---|---|
| Move selection | D-pad, left stick | Arrows, `W A S D` | Scroll wheel, swipe / drag |
| Launch game / select | South (`A` / Cross) | `Enter`, `Z` | Double click / tap |
| Versions, core, or game actions | West (`X` / Square) | `C` | Dynamic **Versions / Core / Actions** button |
| Search library | North (`Y` / Triangle) | `Ctrl+F`, `/`, `V` | **Search** button |
| Switch system tab | `L1` / `R1` | `1` / `2` | Click / tap tab |
| Next or last letter | `L2` / `R2` | `Page Up` / `Page Down`, `Q` / `E` | Scroll bar |
| Cycle view layout | `Select` / Back | `Tab` | View button |
| Open Settings | `Start` | `Space` | **Settings** button |
| Toggle fullscreen | | `F11`, `Alt+Enter` | Window button |
| Open in-game pause menu | Home / Guide | `F1`, `Escape` | Top bar / Back |

## Connecting to emuserver

You can pair emuforge with a self-hosted [emuserver](https://github.com/emuforge/emuserver) from
**Connect to Server** on the welcome screen or **+ Pair Server** in **Settings -> Server**. Once
paired, emuforge keeps a lightweight Server-Sent Events stream (`GET /api/events`) open for live
library changes, rescan progress, Kids catalog updates, and active co-op rooms (even on paired
servers whose library is not currently selected).

### Pairing, HTTPS, and self-signed certificate pinning

- **Pairing formats:** enter your server address and key (`efr_...` or `efk_...`) manually on
  keyboard, touch, or gamepad (no clipboard paste required), scan a QR code on Android, or paste a
  pairing string (`efk_...@https://host:port`, `efk_...@host`, `emuforge://pair?url=...&key=...`,
  or browser sign-in link `https://host/#key=efk_...`). A loading spinner and live status line show
  authentication progress until your library loads.
- **Self-signed HTTPS certificate pinning:** all HTTP and `wss://` traffic validates TLS against
  standard WebPKI roots. If a server uses a self-signed certificate, emuforge rejects the connection
  before sending your Bearer key and prompts you with the leaf certificate's SHA-256 fingerprint.
  Accepting pins `#sha256=<fingerprint>` to that saved server profile and warns you again if the
  certificate ever changes.

### Server keys, virtual-user profiles, and kids profiles

Every API request authenticates with `Authorization: Bearer <key>` using one of two key tiers:

- **Server / Root Key (`efr_...`) and Level 1 Profile Keys (`efk_...`):** every virtual-user
  profile in **Settings -> Server -> Profiles** has its own isolated saves, role (`admin`, `user`,
  or `kids`), allowed systems, and capability flags (**Own Keys** / `can_issue_keys`, **Web**,
  **App**, **Stream**, **Lib Download**, **Co-op**, **Save Sync**, and Kids capabilities). Creating
  a profile via **+ New Profile** immediately mints that profile's primary **Profile Key** and
  displays its scannable QR code and browser sign-in link in one step. Admins can rotate any
  non-admin profile's primary key with **Regen Key** (revoking the previous Profile Key while
  leaving its App Keys intact), edit policy via **Edit**, revoke the full key chain via **Profile
  Settings -> Revoke Keys**, or delete a profile (with confirmation warning that its key chain will
  be revoked).
- **Level 2 - Profile's own scoped App Keys (`Own Keys`):** when signed in as a profile with
  **Own Keys** enabled (or as an admin), **Settings -> Server** shows **My App Keys (QR)** (or
  **Keys (Profile Keys & App Keys)** for admins) with **+ Create App Key**. App Keys are always
  created under the currently signed-in profile and strictly bounded by that profile's policy with
  zero privilege escalation. Non-admins can view and revoke only their own child App Keys while
  their primary Profile Key and admin-only server controls stay hidden.
- **Save sync trust boundary (`Save Sync`):** `allow_save_sync` (on by default) controls whether
  battery saves and savestates sync with `emuserver`. When **Save Sync** is off, `Settings ->
  Server` displays **Local saves only**: the client never uploads or pulls server saves (native
  keeps saves locally on the device and browser WASM stores saves in local IndexedDB), and
  streamed sessions use ephemeral storage without reading or writing server save data.
- **Library downloads vs play (`Lib Download`):** `allow_download` controls **Download to Local
  Library** / direct ROM download actions in the UI without blocking normal browser WASM or native
  gameplay.
- **Kids profiles & curated Kids catalog:** admins can mark titles with **Add to Kids** /
  **Remove from Kids** from the game context menu, Game Info, or Start menu. Any **`kids`**
  profile (or child App Key under it) automatically filters the library to titles tagged for Kids
  (intersected with `allowed_systems` when configured) and enforces that profile's capability flags
  (**Co-op / Multiplayer**, **Stream**, **Lib Download**, **Save Sync**, **Save States**, **Save
  Delete**, **Edit Kids**, and **Settings**).

### Playing from a server: Local Disc Streaming vs Remote Video Streaming

A paired `emuserver` library gives you two distinct ways to play a game:

1. **Play locally (with on-demand disc streaming):** runs the game directly on your own device in
   its local `forge-c` core.
   - Cartridge ROMs and small files download whole once into `server_cache/` (alongside required
     arcade parent/clone sibling ZIPs).
   - **Optical disc images** (`.chd`, `.iso`, `.cue`, `.gdi`, `.cdi`, `.m3u`, `.cci`, `.xiso`, and
     GameCube `.rvz`, `.wia`, `.gcm`, `.ciso`, `.gcz`) **stream on demand** instead of waiting for
     a multi-GB download. emuforge mounts a virtual `ReadAt` disc source that fetches 256 KiB
     blocks via HTTP `Range` (`206`) requests (coalesced up to 2 MiB across 4 worker threads, with
     8 MiB sequential read-ahead and 1 MiB seek prefetch) into a sparse `.part` file plus a
     persistent `.part.map` bitmap. Companion track files (`.cue`+`.bin`, `.gdi`+tracks, `.m3u`
     multi-disc sets) resolve automatically. Once every block has been read, the image promotes to
     a normal local cache file for zero-network offline replays; `server_cache/` enforces a 64 GiB
     allocated-bytes LRU cap automatically. If a network read stalls past 250 ms during gameplay, a
     top **Buffering** pill appears until data catches up.
2. **Stream or Co-op (remote video streaming):** runs the emulator **on `emuserver`** inside a room
   and streams live video and audio to your device (useful for heavy consoles on thin devices,
   browser sessions, or 4-player online co-op). See
   [Streaming settings and hardware decoding](#streaming-settings-and-hardware-decoding) and
   [Live co-op rooms](#live-co-op-rooms) below.

### Multi-version titles and copying game info

- Titles with multiple ROM versions display a corner version badge (such as `2 VER`) across every
  shell, and the `X` button label dynamically reflects what it opens (**Versions (N) & Core**,
  **Versions (N)**, **Switch Core**, or **Actions**).
- Enable **Choose Version Before Launch** in **Settings -> Library -> Region Priority & Versions**
  (or **Settings -> Controllers -> Navigation**) to open the version picker automatically whenever
  you launch a multi-version title. Check **Always launch this version** (click, tap, or press `Y`
  in the picker) to pin a specific ROM version for future launches; pinned versions can be cleared
  at any time in **Settings -> Library -> Region Priority & Versions**.
- Because menu text cannot be highlighted directly, both the **Game Info** overlay (`Select`) and
  the game context menu (right-click or **Actions**) provide **Copy Title**, **Copy Description**,
  and **Copy Game Info** actions that place clean plain-text metadata onto your clipboard.

## Live co-op rooms

With an [emuserver](https://github.com/emuforge/emuserver), a red **LIVE** light blinks at the top of the home screen
while people play together on a server that the app is paired with, also one whose library is not the one that is shown.
Press it, or go up to it with the D-pad, for the list of rooms: **Ask to play** or **Ask to watch** asks the room's host,
and **Return** goes back into a room that you were in.

**Join by link** enters the room of an invite link that you copied, on any server, paired or not. On Android, the
pairing screen takes the link too. **Live Rooms** in the start menu opens the same screen when no light is on.

## In-game pause menu

While playing, pressing the gamepad Home/Guide button (or `F1` / `Escape`) pauses emulation over
the live game frame and opens a theme-matched pause overlay showing the running emulator's text
wordmark, cached game artwork, and quick access to:

- **Resume** and **Quit to Library** (End Room or Leave Room in a co-op room), pinned where they
  are never scrolled away: side by side at the top of the first page (Resume chosen when the menu
  opens, Left and Right between them, Down into the list and Up from its top back to Resume), in
  the header on a phone held upright, and as the first and last entries of FORGE-01's rail
- **Reset:** soft reset or power cycle, further down the first page
- **Save States:** 10 visual slots with live thumbnails and automatic battery-save backups
- **Change Disc:** puts another disc of the game in while it runs. The discs are the files whose
  names differ only by `(Disc 1)`, or those in a playlist (`.m3u`). The game starts with the disc
  that was in the drive the next time, and each disc has its own save states
- **Controls:** per-game or per-core button and analog remapping
- **Core Settings:** live-applied emulator options and extras (shaders, overscan, speed, filters),
  with a gamepad-accessible **Restart Now** banner whenever a changed setting requires a core
  restart
- **Report Compatibility:** opens a pre-filled compatibility or bug report link for the running
  emulator

## System documentation viewer

Open **Settings -> Docs** to read documentation for `emuforge`, `emuserver`, and every official
emulator (including *How it was made*, *Architecture*, *Status*, and hardware guides under
`docs/hw/`). When running standalone, pages are fetched on demand from GitHub (`docs/SUMMARY.md`
and linked markdown files) rather than baked into the binary and cached locally under
`<data_dir>/docs_cache/` for offline reading. When connected to an `emuserver` (browser UI or
paired native app), docs are fetched and cached on the server via `GET /api/docs/{repo}/{path}`
so clients do not make direct requests out to the internet. The viewer supports mouse wheel, touch
swipe, keyboard, and gamepad (`Up`/`Down`, `L1`/`R1` or `L2`/`R2`) scrolling.

## Streaming settings and hardware decoding

In a game streamed from an `emuserver`, **Streaming** appears first in the in-game pause menu with
live-applied controls:

- **Transport** (shown only when the server has WebTransport enabled and this device passes the
  automatic UDP smoke test run on server sync) switches this device live between **WebSockets**
  (TCP) and **WebTransport** (low-latency QUIC/UDP with Reed-Solomon FEC) without restarting the
  game; your choice is remembered across cold launches and co-op joins and falls back to WebSockets
  cleanly if UDP is unavailable. In a co-op room on a WebTransport-enabled server, anyone running
  on WebSockets shows a `WebSockets` (`WS`) badge on their tile and in the People list while
  sharing the same single encoded stream.
- **Stream scaling** (Auto by default) draws the game at the size it takes on your screen, with
  sharp pixels, and its line says what the stream runs at; **Video bitrate** (Auto by default)
  follows the stream's size and frame rate.
- **Encoder, rate control, stats, and volume:** only encoders this player decodes are offered
  (H.264, plus H.265, AV1, and VP9 where this device's hardware decoder supports them; an
  unsupported encoder falls back automatically). Full color (4:4:4) is available in browsers whose
  decoder supports it. Toggle the stats overlay with `F3` (or Select + Down on a gamepad) to view
  active transport and decoder (`VAAPI`, `NVDEC`, `openh264`, etc.), and **Powered by Selkies**
  opens [selkies.io](https://selkies.io/), the open-source streaming stack carrying the game.

**How the app decodes a stream.** On the GPU where it can:

- **Linux:** NVDEC, then VAAPI, with the FFmpeg your system has (`libavcodec` 58 to 62, from FFmpeg 4
  to 8), which the app opens when a stream starts, and neither links nor ships. With VAAPI and FFmpeg
  6.1 or later, the pictures go to a Wayland window from the GPU's memory, without a copy.
- **Windows:** NVDEC, D3D11VA, then DXVA2, where FFmpeg's DLLs are on the path.
- **macOS and iOS:** VideoToolbox, which is part of the system.
- **Android:** `MediaCodec`, which is part of the system. Its pictures go to the screen from the GPU's
  memory, without a copy.

Each of these decodes H.264, and H.265, AV1 and VP9 where the GPU and its driver have them. The app
finds out which by decoding one small picture of each, when it starts with a paired server or when a stream
starts; its log says `this device decodes …`. On Apple's systems it does not use AV1.

| Tried | H.264 | H.265 | AV1 | VP9 |
|---|---|---|---|---|
| Intel Arc, Linux, VAAPI | yes | yes | yes | yes |
| Apple M2, macOS, VideoToolbox | yes | yes | no | yes |
| Pixel 8 Pro, `MediaCodec` | yes | yes | yes | yes |

NVDEC, Windows and iOS were not run with H.265, AV1 and VP9.

Everywhere else, and where the GPU's decoder does not open or stops, H.264 is decoded on the CPU with
openh264. The other three have no decoder on the CPU: in a room the screen then says
`This device can't decode H.265.`, everyone sees it on that person's tile, and the picture is back when the
host chooses another encoder. The `EMUFORGE_HWDEC` environment variable chooses: `off` for openh264
alone, or `nvdec`, `vaapi`, `d3d11va`, `dxva2`, `videotoolbox` or `mediacodec` for that one alone.
`mediafoundation` (Windows' own H.264 decoder, on the CPU) is used only when it is named.

## Camera and microphone in a co-op room

Your own tile in the room's bar turns your camera and your microphone on and off. Both are off when
a room starts. Which ones are used is chosen in the bar, and kept in `settings.txt` (`room_camera`
and `room_mic`); one that is not connected gives way to the system's choice. The others see a small
picture, 240x180 at 15 a second, and a tile lights up while its person is heard. Muting or hiding
someone is for you alone. The voices have their own way to the speakers: the game's volume and its
pause leave them as they are. On a phone, both are let go while
another app is in front or the screen is off, and those that were on come back with the app.

| | Camera | Microphone |
|---|---|---|
| Linux | The system's cameras (V4L2). One that only PipeWire offers is not listed | PulseAudio, or PipeWire in its place; ALSA without them |
| Windows | Media Foundation | WASAPI |
| macOS, iOS | AVFoundation; on iPhone and iPad the front camera first, upright as the app is turned; the system asks you first | Core Audio; the system asks you first |
| Android | Camera2, the front camera first, upright however the phone is held; the system asks you first | AAudio, as for a call, a headset's when there is one; the system asks you first |

**Echo.** With headphones there is none. With speakers, the app takes an echo cancelling source of
PulseAudio's or PipeWire's when there is one, in place of the usual microphone. On PipeWire,
this file as `~/.config/pipewire/pipewire.conf.d/echo-cancel.conf` makes one, after
`systemctl --user restart pipewire`:

```text
context.modules = [ { name = libpipewire-module-echo-cancel, args = { monitor.mode = true } } ]
```

On Android the phone takes the echo out, as in a call. Elsewhere the app cancels no echo. On every system it sends nothing while nobody speaks: sound that
is hardly louder than the room's own noise is left out.

## Command-line options

```text
emuforge [--roms FOLDER]... [--folder SYSTEM=FOLDER]... [--libretro FOLDER]
         [--fullscreen] [--mobile] [--mouse-touch] [--size WxH]
         [--cpu | --software] [--data-dir FOLDER] [--control] [--agent]
emuforge --play SYSTEM GAME [core options]...
emuforge --install-desktop
emuforge --version
```

- `--mobile`: starts in mobile layout for this run without changing your saved `mobile_mode`
  setting.
- `--mouse-touch`: translates left mouse presses and drags into single-finger touch events
  (tap, vertical/horizontal scroll with kinetic fling, touch-editor drag, and in-game on-screen
  touch controls) so mobile and touch UX can be tested directly on desktop.
- `--size WxH`: sets the initial desktop window size in logical pixels (for example `412x915` for
  portrait phone or `915x412` for landscape handheld).
- `--cpu` / `--software`: forces pure-CPU software rendering with animations snapped off, useful
  for low-power machines, VMs, or deterministic headless testing.
- `--play SYSTEM GAME`: launches a single game directly in the system's core without opening the
  library shell.
- `--libretro FOLDER`: registers an optional desktop folder of third-party `*_libretro` shared
  libraries (each with its matching `.info` file). Official emuforge cores remain the default; use
  the Versions / Core picker on any game to switch cores per game or per system.
- `--data-dir FOLDER`: overrides the default data directory (`~/.local/share/emuforge` on Linux,
  `~/Library/Application Support/emuforge` on macOS, `%APPDATA%\emuforge` on Windows).

## Data directory layout

All user configuration stays inside `<data_dir>`:

- `settings.txt`: human-readable `key = value` configuration (unknown keys are preserved across
  updates).
- `library.sqlite`: indexed games, hashes, metadata cache, and player overrides (`meta_player`).
- `pictures/`: resized cached artwork (covers, heroes, logos, and screenshots).
- `server_cache/`: locally cached ROMs, cores, and artwork downloaded from paired `emuserver`
  instances (inspectable and clearable from **Settings -> Server** or **Settings -> Library**).
- `cores/<id>/`: dynamically installed `forge-c` shared libraries and `installed.json` metadata.
- `own-cores/`: optional user- or developer-supplied local `forge-c` core builds selectable via the
  **Own Build** channel in **Settings -> Cores** (also accepts `EMUFORGE_CORES_DIR`).
- `core_settings/`: per-core profiles and per-game overrides.
- `docs_cache/`: offline cache of documentation fetched by **Settings -> Docs**.
- `credentials.toml`: optional personal API keys (for example SteamGridDB or IGDB), stored with
  restricted file permissions and never synced or uploaded.
