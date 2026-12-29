# emuforge/frontend: rules for agents and contributors

This is the reference multi-console frontend for emuforge. Our emulator cores run
extremely lean, so the frontend must match them: instant startup, smooth handling
of massive ROM libraries (10,000 to 50,000+ games), minimal CPU use in software
rendering mode, near-zero CPU when idle, and lean GPU-accelerated rendering.

Read this before changing any view, shell, renderer, settings screen, or library
code. These rules are permanent invariants.

## 0. License boundary (`MPL-2.0`, strict)

- **`frontend` is strictly `MPL-2.0`.** Never port, copy, translate, or
  reimplement code or format parsers from `GPL-*` emulator repositories (such as
  `gcemu`, `ps2emu`, `xbemu`, etc.) or upstream GPL codebases (such as Dolphin)
  into `frontend`.
- **No agent-written "clean-room" reimplementations after reading GPL code.** An
  agent or contributor that has read GPL source code cannot write a "clean-room"
  MPL-2.0 reimplementation in `frontend`.
- **Keep `frontend` format-agnostic.** Disc streaming in `src/front_server.rs`
  and `src/server_files.rs` operates strictly on generic byte-range `ReadAt`
  streams (`forge_disc::opened::open_at`), and canonical game identification for
  GPL emulator container formats (such as GameCube `.rvz`/`.wia`) stays inside
  the dynamically loaded `forge-c` core (`emuforge_identify`).

## 1. Zero-poll idle and redraw discipline

- **Draw only when state actually changes.** `Front::changed()`, `Home::changed()`,
  `Setup::changed()`, and `InGame::changed()` must return `false` once active
  animations, toasts, or caret blinks settle. Never return `true` from `changed()`
  simply because a background receiver or channel exists (`Option<Receiver<...>>`);
  drain background results in `tick()` and schedule a modest `next()` wake-up
  (for example 100-150 ms) while waiting.
- **Guard analog noise.** Compare gamepad snapshots with `pads_meaningfully_changed`
  (deadzone quantization on sticks and triggers) so idle stick drift never forces
  60 fps repaints.
- **Snap animations in software mode.** Every continuous animation (`anim.rs`),
  ambient crossfade, artwork arrival fade-in (`HomeAnim::art_alpha`), and spring
  scroll must settle immediately on CPU canvases (`!canvas.is_gpu()`) with zero
  scheduled wake-ups.
- **Keep GPU transitions quick and debounced.** On GPU, use
  `style::draw_blended_hero()`, `style::draw_fade_logo()`, and
  `draw_contained_cover_alpha()` so newly loaded covers/heroes/logos fade in
  smoothly (~150 ms) and selection changes crossfade quickly (~180 ms) with
  fast-scroll debouncing (`HomeAnim::on_focus_change`). Never bypass
  `HomeAnim::hero_in_alpha` / `hero_out_alpha`.

## 2. Massive library scaling (O(1) per frame)

Assume `Home.groups` and `Library.games` hold 50,000+ entries. Never add an
`O(N)` pass over all games or groups inside `draw()`, `draw_gpu()`, or per-item
render loops.

- **Use `Home::LibraryCache`.** Always read `home.visible()`, `home.tabs()`,
  `home.system_count(s)`, `home.favorite_count()`, and
  `home.scraped_and_playable_counts()` (backed by `groups_gen`, `favorites_gen`,
  and `meta_gen`). Never iterate `home.groups` to count systems, favorites,
  scraped entries, or playable entries during rendering.
- **Hoist invariant lookups out of item loops.** Never call `active_tab()`,
  `visible()`, or `tabs()` inside a per-card/per-row loop.
- **O(1) zero-allocation lookups on hot paths.**
  - Favorites lookup uses `Home.favorites_index` (`HashMap<String, HashSet<String>>`),
    never linear scans or `format!("{sys}:{name}")` allocations per tile.
  - `Meta` maps are keyed by `HashMap<usize, HashMap<String, V>>`, so lookups take
    `(system, &str)` with zero `String` allocations.
  - `libretro::choice_of()` returns a `bool` under lock without cloning the
    `Choices` map; never clone `Choices` in `games::player_for()`.
  - `Home::facts_only_of()` returns `Option<Arc<Facts>>` (cheap ref-count bump,
    never cloning `Facts` or its strings).
  - `groups::matches_plain()` / `closeness_plain()` take pre-normalized queries
    and short-circuit immediately on empty search.
- **Gate viewport prefetching.** `want_seen()` must remain keyed on the visible
  viewport `(groups_gen, meta_gen, tab, top, seen)` so unchanged frames do not
  rebuild metadata request lists.
- **Skip redundant regroups.** Guard `set_regions()` when the region list is
  unchanged, and guard `with_meta()` regrouping when `!meta.has_groups()`.

## 3. Zero disk I/O and zero heavy decode inside `draw()`

- **Never touch the filesystem inside `draw()` or `draw_gpu()`.** Do not call
  `std::fs::read_dir`, `std::fs::read`, `CoreProfileStore::load`, `scan_cores`,
  `list_game_slots`, or `list_backups` during rendering. Cache filesystem views
  (as in `StateThumbCache` and `SetupView.core_summaries`) and invalidate only on
  explicit user mutations or navigation resets.
- **Preserve raster caches across Settings open/close.** Reuse `SetupView` via
  `SetupView::reset_navigation()` instead of reconstructing it from scratch, so
  rasterized `ControllerArt` (800x520 SVGs), `system_icons`, `wheel_cache`, and
  `touch_rgba` stay warm.
- **Lazy, cached SVG rasterization only.** Bundled emulator text wordmarks
  (`<id>-text.svg`) must be rasterized lazily on first visible draw through
  `style::emulator_wordmark_at()` / `style::emulator_wordmark_by_folder()`
  (backed by `OnceLock`), never eagerly at startup. Keep Settings grids culled by
  `clip_top..clip_bot` so off-screen tiles do not rasterize until scrolled into
  view.

## 4. Lean GPU and software rendering (`draw.rs`, `style.rs`, `shells/*`)

- **Gate GPU-only effects behind `canvas.is_gpu()`.** Never call
  `canvas.radial_glow()`, `canvas.shadow()`, `canvas.focus_glow()`, or compute
  `hero_blur` in software mode (`!canvas.is_gpu()`).
- **Use slot-specific artwork helpers.** Call `facts_only_of()`, `cover_of()`, or
  `hero_of()` instead of `artwork_of()` whenever a view does not need every slot
  or a blurred backdrop.
- **Keep `Image` mipmaps lazy.** `Image::new()` must only store top-level RGBA8
  pixels and defer CPU box-filter mipmap chains to `OnceLock` (`Image::mip_for`),
  so GPU-accelerated mode pays zero CPU mipmap cost and saves ~33% RAM.
- **Keep text measurement and layout linear and allocation-free.**
  - `Text` fonts stay shared process-wide via `OnceLock` (`SharedFonts`).
  - `Text::fit()` returns `Cow<'a, str>` (borrowing when text already fits).
  - `Text::wrap()` stays linear word-by-word (never quadratic prefix re-measurement).
  - CPU `Text.glyphs` cache stays bounded (`MAX_CPU_GLYPHS`), and GPU `GlyphAtlas`
    rotates texture IDs safely on mid-frame overflow rather than overwriting active
    frame glyphs.
- **Keep software rasterizer loops branch-lean.** In `draw.rs`, preserve the
  opaque-destination fast path in `blend_span_alpha`, corner-vs-interior span
  splitting in `rounded_grad_v`/`rounded_grad_h`, and the 2-slot scaled image
  cache (`Image::with_scaled`).
- **Pause menus use GPU when available.** `InGame` implements
  `GameMenu::draw_gpu` via `Canvas::recording` + `Video::draw_ui_over` so the
  pause overlay renders in VRAM instead of uploading a full-screen CPU bitmap.
- **Keep `Canvas::Inspect` accurate.** Outline primitives (`outline`,
  `chamfered_outline`) must return early in `Target::Inspect` and never push
  solid interior paints that break `low_contrast` lints.

## 5. Fast startup and background scanning

- **No `2*N` SQLite startup queries.** `Library::scan()` hydrates cached file
  identities and play counts in two bulk `SELECT` queries, sets
  `busy_timeout(5s)`, and uses hash-indexed updates in `take_found()` / `keep()`
  when batches exceed 4 items.
- **Filter before `stat()`.** Directory walks use `places::list_for_games()` so
  directories and non-ROM files skip `stat()` syscalls.
- **Batch background wake-ups.** The `identify` thread wakes immediately for the
  first 8 results (fast first-paint feedback) and then batches every 32 results
  or 150 ms.
- **Avoid duplicate metadata RAM.** `meta::worker` tracks sent snapshots by a
  `u64` hash fingerprint, not by storing a second copy of `Facts` and
  `PictureFiles`. Keep `idx_meta_matches_grp` indexed in SQLite.
- **Track core status cheaply.** Poll `cores::loaded_count()` and
  `CoreUpdater::version()` (`AtomicU64`) instead of locking/iterating core maps
  on every UI tick.

## 6. Layout, zoom padding, and branding conventions

- **Account for focus zoom inside clip rects.** Any zoomed or lifted card
  (such as DECK Big Grid, Couch List, and Portrait Carousel) must reserve
  `zoom_pad_x`, `zoom_pad_y`, lift offset, and focus-ring width inside its scroll
  content padding and clip bounds so focused items never clip on top, left, or
  right edges.
- **Never leave a button out for want of room.** A row of buttons takes more rows
  (`style::flow`, `style::dialog_buttons`), or shorter labels and then icons where
  its height is fixed. Never `break` or skip one that does not fit.
  `inspect::tests::no_button_is_hidden_by_a_small_screen` checks every shell and view.
- **Nothing is pinned over a settings page's rows.** Cards scroll with them.
- **Shell logos and emulator wordmarks.**
  - Draw the 4 shell emblems (`DECK`, `KART`, `FOLIO`, `FORGE-01`) with
    `style::draw_shell_logo()` (pure vector primitives, zero startup decode).
  - Where layout space allows (FOLIO headers/spotlights, hero headers, inspector
    cards, Appearance Emulator Themes), pair the lazily cached emulator text
    wordmark (`style::draw_wordmark_badge`) alongside the readable system name.

## 7. Internationalization (16 locales, mandatory)

All user-facing UI strings must stay localized across all 16 supported languages
(`en`, `es`, `pt`, `fr`, `de`, `it`, `nl`, `pl`, `ru`, `tr`, `vi`, `da`, `ja`,
`zh-CN`, `zh-TW`, `ko`). See `harness/guides/i18n.md` for full rules.

- **Use `crate::i18n::t` / `tf` for every interactive and visible string:** never
  introduce hardcoded user-facing English strings in buttons, context menus,
  overlays, modals, tabs, tooltips, or pause-menu rows. Add dotted keys to
  `assets/i18n/en.json` and update all 15 other `assets/i18n/*.json` files in
  the same change.
- **Pause menu & core settings stay frontend-owned:** all in-game pause menu and
  **Settings -> Core Settings** labels, descriptions, categories, and common
  values are localized in `src/core_settings.rs` (`localized_label`,
  `localized_value`, `description_for`, `SettingCategory::label`/`subtitle`).
  When adding a new core setting ID to `core_settings.rs`, add its
  `core_setting.label.<id>` and `core_setting.desc.<id>` keys across all 16
  locales; never add translations inside emulator core repositories.
- **Zero draw-time I/O and zero allocation:** `i18n::t` returns `&'static str`
  from an embedded `OnceLock` table; `i18n::current()` is a single atomic load.
- **CJK glyph coverage:** whenever new Japanese, Chinese, or Korean characters are
  added to `assets/i18n/{ja,zh-CN,zh-TW,ko}.json`, regenerate
  `assets/fonts/NotoSansCJK-Subset.otf` with `python3 tools/subset_cjk.py`.
- **Audit and verify:** run `python3 tools/check_i18n.py --scan-ui` and
  `cargo test`, which enforce 100% key parity, placeholder parity, `core_settings`
  key coverage, bundled font glyph coverage, and `emuforge --agent` layout lints
  across longer (`de`, `es`) and CJK (`ja`, `zh-TW`) locales.

## 8. Verification and cross-target checks before committing

**Every commit to `frontend` must pass cross-target checks, not just native
Linux.** Native `cargo test` and `cargo clippy` do not compile
`#[cfg(target_os = "android")]`, `#[cfg(target_family = "wasm")]`, or Apple/Windows
paths, which has repeatedly broken CI on `main`.

Run the full local precheck script in `repos/frontend` before committing:

```sh
tools/check.sh
```

This runs `format`, `clippy` (Linux `--all-targets -- -D warnings`), `tests`,
`i18n`, `docs`, `titles`, `android` (`cargo ndk -t arm64-v8a -P 30 clippy -p frontend --lib --locked -- -D warnings`,
which also checks the local `../forge` `forge-app` Android + `scan` code), and
`wasm` (`frontend --lib` and `emuserver-web` on `wasm32-unknown-unknown`).
You can also run individual steps (for example `tools/check.sh android wasm`),
and `android` must actually run (not be skipped) on any machine with the Android
NDK installed; set `EMUFORGE_REQUIRE_ANDROID=1` or invoke `tools/check.sh android`
explicitly if you want a missing NDK to fail fast.

Additional platform rules:
- **When bumping or editing `../forge` alongside `frontend`:** also run `forge`'s
  cross-target clippy checks (`aarch64-linux-android`, `aarch64-apple-darwin`,
  `aarch64-apple-ios`, and `wasm32-unknown-unknown` in `repos/forge/AGENTS.md`)
  so `forge-app` regressions are caught before committing.
- **When editing `#[cfg(target_os = "macos")]`, `#[cfg(target_os = "ios")]`,
  `#[cfg(target_vendor = "apple")]`, or `#[cfg(target_os = "windows")]` code in
  `frontend`:** Linux cannot cross-compile `frontend`'s C dependencies (`opus`,
  `openh264`, `rusqlite`) for Apple or MSVC targets, so verify those changes on
  the macOS build host or Windows VM (or state explicitly that the platform check
  was not run).

For UI or shell changes, also verify with `emuforge --agent` (and
`emuforge --cpu` when checking the pure-CPU software window path, always using a
temporary `--data-dir`) across desktop and mobile presets in both Dark and Light
modes, confirming 0 structural/contrast lints and cleaning up any temporary PNGs
or folders when finished.
