# Every emuforge core in one lean app

**emuforge** is the official cross-platform front end for emuforge's Rust emulator cores, and a
live reference implementation for third-party front end developers building on the `forge-c` v0.2
ABI. Point it at your ROM folders once: it auto-discovers systems, downloads verified Stable cores
on demand from emuforge's hub, keeps saves compatible with each standalone emulator, and renders
four distinct desktop and mobile themes while idling at near-zero CPU.

## Designed for players

- **Zero bundled core bloat on desktop:** the app links no emulator crates at compile time. When a
  system appears in your library, emuforge fetches its signed/checksum-verified `forge-c` core from
  `emuforge.org/hub/api/v1/manifest.json` and hot-loads it without restarting.
- **Four switchable themes with Dark, Light, 26 emulator palettes, and 16 languages:** switch live
  between **DECK** (10-foot handheld and couch shell), **KART** (cartridge rack and PVM monitor
  bay), **FOLIO** (editorial museum archive), and **FORGE-01** (industrial command deck), localized
  across 16 languages (including CJK) with a dedicated Mobile Mode layout for phones and small
  touchscreens.
- **Gamepad-first from boot to pause:** browse, search with an on-screen keyboard, remap
  controllers on real console diagrams, switch regions or versions, and open an in-game pause menu
  with savestate thumbnails without ever reaching for a mouse.
- **Your own server, disc streaming, and friends in it:** paired with an
  [emuserver](https://emuforge.org/server/), the app plays its library locally with on-demand
  optical disc streaming, streams server-hosted games over WebSockets or WebTransport (QUIC/UDP),
  and joins rooms where up to four play one game with webcams, voices, and chat.
- **Optional third-party libretro support on desktop:** point emuforge at an existing libretro
  cores folder to run alternative cores alongside official emuforge cores per system or per game.

## Built as a reference for frontend integrators

Every capability emuforge uses (dynamic `forge-c` loading, live-applied core settings, controller
SVG diagrams, zero-copy/GPU presentation, savestates, and the hub manifest) is public and shared
via `forge`. If you are building your own launcher, handheld OS, or web front end, see
[Integrating emuforge cores](integrating.md) and [Architecture and performance](architecture.md).
