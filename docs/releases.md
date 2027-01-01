# Releases

Versioned release notes for the emuforge frontend.

## 0.3.0

Major feature and stability milestone expanding the catalog to 26 systems, adding 16-language
localization, low-latency WebTransport streaming, two-level `emuserver` Profile and App Keys, a
built-in documentation viewer, safer live core management, and critical multi-game memory leak
fixes.

### New

- **Three new official systems (26 systems total):**
  - **Sega Dreamcast (`dcemu`):** full catalog, theme palette, controller diagram, folder discovery
    (`dc`, `dreamcast`, `segadreamcast`), offline title list, `.gdi`/`.cdi`/`.chd` disc support,
    and browser WASM support alongside `n64emu`.
  - **Nintendo GameCube (`gcemu`):** full catalog, theme palette, folder discovery (`gc`,
    `gamecube`, `ngc`), core settings, and on-demand HTTP Range disc streaming for `.rvz`, `.wia`,
    `.gcm`, `.ciso`, and `.gcz` containers via `forge-disc`'s generic `ReadAt` interface.
  - **Nintendo Switch 2 (`nx2emu`):** full catalog, theme palette, folder discovery (`nx2`,
    `switch2`, `ns2`), container identification (`.nx`, `.nup`), and IGDB title-match metadata.
- **16-language localization & CJK typography:** full UI, Settings, pause menu, modals, co-op
  rooms, and core settings translated across 16 locales (`en`, `es`, `pt`, `fr`, `de`, `it`, `nl`,
  `pl`, `ru`, `tr`, `vi`, `da`, `ja`, `zh-CN`, `zh-TW`, `ko`) with automatic OS locale detection
  and a compact 182 KiB bundled Noto Sans CJK subset font.
- **WebTransport (QUIC/UDP + FEC) streaming:** automatic UDP reachability probing on `emuserver`
  sync, live switching between **WebSockets** and **WebTransport** without restarting the game,
  persisted transport preference across launches and co-op joins, and `WS` fallback badges on co-op
  room tiles and the People list.
- **Two-level `emuserver` access control, virtual-user profiles, and Kids profiles:**
  - Replaced legacy kiosk/passkey modes with a clean 3-role model (`admin`, `user`, `kids`),
    primary **Profile Keys** (`efk_...`) minted on profile creation with one-step QR/browser links,
    scoped child **App Keys** with strict policy intersection (zero privilege escalation), manual
    server key sign-in modal with loading spinner, and **Regen Key** / **Revoke Keys** management.
  - Added the **Save Sync** trust boundary (`allow_save_sync`, falling back to local-only saves
    when off), **Lib Download** (`allow_download`) gating, platform core playability scoping, and
    curated Kids catalog management (**Add to Kids** / **Remove from Kids**).
- **System documentation viewer (`Settings -> Docs`):** browse documentation for `emuforge`,
  `emuserver`, and every official emulator (including `docs/hw/`) with local offline caching
  (`docs_cache/`) standalone or proxied through `emuserver` (`/api/docs/{repo}/{path}`) when
  paired.
- **Safer core management & `Own` / `Stable` / `Nightly` channels:** live switching between local
  **Own Build** (`own-cores/` / `EMUFORGE_CORES_DIR`), **Stable**, and **Nightly** without
  restarting; stage-and-probe installs that never overwrite a working core on failure; Unix `dlopen`
  pathname cache bypass for in-place rebuilds; automatic on-disk core refresh when opening
  **Settings -> Cores**; and alphabetical sorting of **Cores** and **Core Settings**.
- **Library, navigation, and input upgrades:**
  - **Hardware subsystem classification & format badges:** distinguishes subsystems inside
    multi-system cores (e.g. Atari 2600/5200/7800, Mega Drive/Sega CD/32X, GB/GBC/SGB, PCE/PCE CD),
    displays file format badges (`CHD`, `BIN/CUE`, `RVZ`, `NX`, etc.), and adds **Sort by System**.
  - **Multi-version badges & launch picker:** `N VER` corner badges, dynamic `X` action label,
    optional **Choose Version Before Launch**, and **Always launch this version** pinning.
  - **Frontend Navigation & Input settings tab:** customize confirm/back swap, L2/R2 letter jump,
    tab wrap, and rebind/unbind frontend navigation buttons, plus full gamepad navigation across
    **Settings -> Server** and gamepad-accessible in-game **Restart Now**.
  - **Copy Game Info:** plain-text clipboard copy for Title, Description, and full Game Info.
  - **Disc streaming buffering pill & live rescan feedback:** debounced top **Buffering** indicator
    during remote disc stalls (>250 ms), live rescan diff banners (local and server SSE), and
    background progress strips visible inside Settings.

### Better & Fixed

- **Multi-game memory, thread, and GPU resource leak fixes (`forge` `2438b20`, Android/iOS bundled
  cores):**
  - Reuses a single long-lived `gilrs` gamepad subsystem across game launches and pause menus
    (eliminating the 2-thread + `/dev/input/event*` FD leak per game on Linux).
  - Releases all imported GPU interop buffers/semaphores, DMA-BUF frames, Android
    `AHardwareBuffer` caches, and macOS Metal/IOSurface handles before core teardown, and trims
    glibc malloc arenas on Linux after closing a game.
  - Adds `Console::loading()` and initial-frame repaint on resume from the pause menu.
  - Mobile builds (`emuforge-arm64-android.apk` and `emuforge-arm64-ios.ipa`) bundle the updated
    hub cores including **`xbemu 0.1.9`** (clean per-boot `VkDevice`/RAM/thread shutdown) and
    **`ps2emu 0.2.2`** (Vulkan upload buffer and `VkDevice` leak fix).
- **Dreamcast `.gdi` / `.cdi` remote disc streaming:** added `.gdi` (multi-file) and `.cdi` to
  on-demand `emuserver` disc streaming so multi-track `.gdi` sets stream companion tracks via
  `GameFiles` instead of downloading only the descriptor file.
- **Co-op camera and platform polish:** fixed YUYV 4:2:2 webcam chroma plane cropping so Linux
  V4L2 and Windows Media Foundation webcams keep U/V aligned vertically with luma in both local
  previews and encoded H.264 streams, ported Selkies Media Foundation, V4L2, and BT.709 color
  fixes for room webcams, added `cabemu` full-size save import, and linked native client releases
  plus async save status in web builds.

### Documentation

- [Getting started and using](using.md) | [Library, metadata and artwork](library.md) |
  [Themes and layouts](themes.md) | [Controls and touch overlay](controls.md) |
  [Saves and savestates](saves.md) | [Supported systems and cores](systems.md) |
  [Integrating emuforge cores](integrating.md) | [Architecture and performance](architecture.md) |
  [Releasing](releasing.md)

## 0.2.5

### New

- **PlayStation 2 (`ps2emu`):** full system integration across all four UI shells, folder discovery (`ps2`,
  `Sony - PlayStation 2`), disc/ELF identification, 8 MB memory card sync, IGDB/REG-Vault metadata, and core settings
  classification.
- **Native-only server core schemas:** browser frontends connected to emuserver now show pre-launch Global and Per-Game
  Core Settings for server-streamed native-only systems (`n64emu`, `xbemu`, `ps2emu`) and merged native GPU settings for
  dual WASM+native cores (`ps1emu`).

### Better

- **Mega Drive art and descriptions:** a cartridge that is known by its file's name is looked up as a cartridge, and not
  as a Mega CD disc. Cartridges that emuforge's lists do not have are looked up as cartridges on the other systems too.
- **Core interface 0.5 (`forge`):** picks up pipelined zero-copy DMA-BUF streaming support and the descriptor cache fix
  preventing WASM and native builds with the same version from shadowing each other's settings.

## 0.2.4

Faster large-library scanning, manual game identification, direct console folder detection, and server cache management. (Supersedes unpublished `0.2.3` after fixing Android `HardwarePicture` compilation against `forge`.)

### New

- **Two-pass ROM identification:** Pass 1 matches clean retail filenames against bundled offline title lists (covering all 21 emuforge systems with title lists and refreshed automatically from every emulator repository on each CI build) and cached hub catalogs in milliseconds with zero archive extraction. Pass 2 deep-scans only unmatched, non-retail (beta, proto, hack), disc, and arcade files across a parallel background worker pool, saving partial progress continuously to `library.sqlite` and resuming cleanly across restarts.
- **Per-game status and manual identification:** Every game displays its identification state (`Verified`, `Name Match`, `Manual`, `Identifying`, or `Unidentified`) in details views and Game Info.
  - Open **Identify Game...** from a game's context menu or Game Info to search and manually link any file to a canonical title, run a single-file **Deep Scan File**, or clear a manual match.
  - Run **Deep Scan Library** in **Settings -> Library** to hash-verify remaining files on demand.
- **Hide Unidentified Games:** Added a **Hide Unidentified Games** toggle (off by default, `hide_unidentified = off/on` in `settings.txt`) in **Settings -> Library** to hide unidentified and unsupported ROMs across the library, search, favorites, and system tabs until turned back off.
- **Direct console folder detection:** **Add ROM Folder** now recognizes direct per-console folders (such as `cdgames/psx` or `roms/nes`), subfolders inside a console folder (such as `psx/RPGs`), and custom-named folders containing unambiguous console ROM extensions without extracting archives, and notes when sibling console folders exist in the parent directory.
- **Server cache management:** Added a **Local Server Cache** size breakdown (ROMs, cores, and artwork) with one-click cleanup in **Settings -> Server** (available even when disconnected) and a **Clear Server Cache** option in **Settings -> Library** whenever cached server files exist. Removing a saved server automatically deletes its cache directory, and orphaned `server_cache/` directories are pruned on startup.

### Better

- **Live identification progress banner:** All four themes (**DECK**, **KART**, **FOLIO**, and **FORGE-01**, desktop and mobile) display a live progress strip while background library identification is running.
- **Large-library scanning CPU efficiency:** Throttled UI re-sorting and regrouping during batch identification, skipped redundant ZIP disc probing for pure cartridge systems, and avoided extra buffer copies when stripping cartridge headers.
- **Quieter arcade scanning logs:** Downgraded per-file unsupported arcade ROM set refusal messages from `INFO` to `DEBUG`.

### Documentation

- [Getting started and using](using.md) | [Library, metadata and artwork](library.md) |
  [Themes and layouts](themes.md) | [Controls and touch overlay](controls.md) |
  [Supported systems and cores](systems.md) | [Integrating emuforge cores](integrating.md) |
  [Releasing](releasing.md)

## 0.2.2

Games that run on your server, and playing them together.

### New

- **Stream and Co-op** beside **Play**, for the games of an emuserver that the app is paired with. The game runs on the
  server, and its picture comes to the app.
  - The GPU decodes it on Linux, Windows, macOS, iOS and Android where it can: H.264, and H.265, AV1 and VP9 where the
    device has them. Elsewhere the processor decodes H.264.
  - The picture has the size of your screen, and the menu over the game has the stream's settings and figures (`F3`).
- **Rooms:** up to four play one game, in the app and in browsers, and more can watch.
  - A red **LIVE** light on the home screen says that somebody plays. Press it to ask to play or to watch, or come in by
    an invite link, also on a server that the app is not paired with.
  - The room's bar under the game has the people, their controllers, the chat and the server's games. It is laid out as
    SealSkin's collaboration room, in your theme.
  - **Webcams and voices,** with the choice of the camera and the microphone, and a way to mute someone for yourself.
  - A connection that is lost comes back by itself.
- **Your server's sign-in settings** in the app, for its admins.

### Better

- **Phones:** larger rows and buttons in every menu, words that are no longer too small, Android's own keyboard for text,
  and Back goes one step at a time.
- **Resume** and **Quit** stand side by side at the top of the menu over a game.
- **Integer scaling** that is on for a game is used from its start.

## 0.2.1

Arcade games, your own server, and touch controls that fit the game.

### New

- **Arcade:** cabemu's games are a system of their own, with descriptions and artwork from Arcade Italia.
  On the keyboard they have MAME's keys: coins on `5` to `8`, starts on `1` to `4`.
- **Your own server:** the app pairs with emuserver and plays its library. Discs are read as they are
  needed, and saves and savestates are the same on every device.
  - Pairing is by a key, or on Android by a QR code, with the camera or from a picture.
  - A server with its own certificate is asked about, with the certificate's SHA-256, as a browser does.
    What you accept is kept, and you are asked again when the server has another one.
  - **Download to Local Library** gets a server's game, with all of its files, into your own folder.
  - A server that does not answer when the app starts is asked again, with a way to another library.
- **Touch controls that fit the game:**
  - Arcade games have their own number of buttons, a joystick under your thumb, and a low layout for
    vertical games. Racing games have pedals, gears and their own buttons by name, light guns shoot where
    you tap, and games with two joysticks have two.
  - PlayStation games have the Digital Pad or the DualShock. The game decides, and **Controller** on the
    Touch page chooses by hand.
  - On Android, a finger on the picture is the stylus or the mouse, as for a Nintendo DS.
- **Volume** is a slider on the first page of the menu over a game, in every theme, for that game. Core
  Settings has the same slider for a whole console and for a profile.
- **Change Disc** in the menu over a game with several discs, also from an `.m3u` playlist.
- **Folders of other front ends** are found as they are: ES-DE, Batocera, RomM and iiSU, No-Intro and
  Redump names, `roms/{system}` and `{system}/roms`, and a disc in its own folder.
- **The triggers skip by letter** (`L2`/`R2`, `Page Up`/`Page Down`), and show the letter.

### Better

- **Controls** lists every control with its gamepad button and its key, also for controllers with sticks.
- What you change in the menu over a game is there the next time that it starts, and each setting is on
  its own page. A game whose settings are the same as its profile's again is no longer shown as Custom.
- **Neo Geo** games have their facts and pictures: cartridge sets from Arcade Italia, discs from IGDB and
  from Arcade Italia, and both can be searched by hand.
- Questions are as big as what they say, the ring around what is selected is whole, and the edge of a
  hero banner no longer shines through its shade.

### Fixed

- **Edit 1:1 Over Game** no longer closes the app.
- The app could close on its first start, when the same core was downloaded twice at once.

### Documentation

- [Getting started and using](using.md) | [Themes and layouts](themes.md) |
  [Controls and touch overlay](controls.md) | [Supported systems and cores](systems.md) |
  [Integrating emuforge cores](integrating.md) | [Releasing](releasing.md)

## 0.1.2

Mobile touch polish, smooth scrolling and clipping across all four themes, desktop touch and
mouse-to-touch testing support, in-game pause menu stability fixes, and `xbemu` Android bundling.

### Highlights

- **Kinetic touch scrolling and mobile UX:** added inertial touch fling scrolling with touch-down
  catch across mobile lists, carousels, tabs, sheets, Settings, and pause menus; fixed horizontal
  touch scrolling on FOLIO's bottom strip; hid the unused Cores settings tab on bundled mobile
  packages; and surfaced **Scan Missing Metadata** prominently in Settings.
- **Smooth scroll clipping, padded windows, and edge blending:** replaced premature pop-out guards
  with proper scroll scissor clipping across all four themes (DECK, FOLIO, KART, and FORGE-01),
  Settings, and pause menus; padded windowed scroll loops by 2 items on each side so cards never
  flash in or out; docked DECK mobile carousels cleanly to the bottom thumb zone on tall portrait
  screens; preserved full focus-glow and drop-shadow clearance; added leak-free edge fades on
  borderless floating scroll areas; and aligned KART Marquee and FORGE-01 Hero/Wall scroll clips
  with their defined architectural edges.
- **In-game pause menu fix:** prevented window redraw events (`RedrawNeeded` / `RedrawRequested`)
  from overwriting the active host pause menu with the raw game frame, fixing the 1-frame flash on
  first open and the frozen reopen screen after resuming.
- **Unified Play CTA:** all Play buttons now consistently read `PLAY` instead of switching to
  `CONTINUE` based on play count.
- **Desktop touchscreens and testing flags:** enabled native `WindowEvent::Touch` and in-game touch
  overlays on desktop OSes, and added `--mobile`, `--mouse-touch`, and `--size WxH` CLI flags to
  test mobile and touch layouts directly on desktop.
- **Android bundled cores:** Android APK builds now bundle all 22 official arm64-v8a cores from the
  hub manifest, including `xbemu` (`0.1.1`), with probe failure diagnostics logged cleanly.

### Documentation

- [Getting started and using](using.md) | [Themes and layouts](themes.md) |
  [Controls and touch overlay](controls.md) | [Supported systems and cores](systems.md) |
  [Integrating emuforge cores](integrating.md) | [Releasing](releasing.md)

## 0.1.1 - Alpha baseline

First alpha baseline release of the emuforge frontend across Linux, macOS, Windows, Android, and
iOS. (Supersedes untagged/unpublished `0.1.0` after fixing Apple release artifact packaging.)

### Highlights

- **Dynamic `forge-c` core host and auto-updater:** zero bundled emulator crates on desktop;
  automatic discovery for all 21 official emuforge systems with SHA-256 verified Stable/Nightly core
  downloads from `emuforge.org/hub/api/v1/manifest.json` and hot-loading without restart.
- **Four switchable interface themes:** **DECK**, **KART**, **FOLIO**, and **FORGE-01**, each with
  Dark, Light, Auto OS, Custom color wheel, and all 21 official emulator palettes, plus a persisted
  **Mobile Mode** layout for phones and touchscreens.
- **GPU-accelerated UI and lean software fallback:** instanced OpenGL/GLES and Metal 2D rendering
  with debounced Hero artwork crossfades, true per-pixel edge feathering on frameless heroes, zero
  idle wakeups, O(1) 10,000+ game library caching, and a `--cpu` pure-software mode.
- **Complete in-game experience:** theme-matched pause menus showing emulator text wordmarks and
  cached game artwork, 10 visual savestate slots with battery-save backup protection, visual SVG
  controller remapping, live core settings, and shared save folders with standalone emulators.
- **Library, metadata, and artwork tools:** background content hashing, regional version grouping,
  optional desktop libretro core support, offline-safe SQLite caching, and a multi-provider
  **Change Artwork** gallery picker.

### Documentation

- [Getting started and using](using.md) | [Themes and layouts](themes.md) |
  [Controls and touch overlay](controls.md) | [Supported systems and cores](systems.md) |
  [Integrating emuforge cores](integrating.md) | [Releasing](releasing.md)
