# Releases

Versioned release notes for the emuforge frontend.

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
