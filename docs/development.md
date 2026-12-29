# Development and testing

## Building and running locally

Requires Rust `1.100.0` (selected automatically by `rust-toolchain.toml`). On Linux, install ALSA
and udev development headers (`libasound2-dev libudev-dev` on Debian/Ubuntu):

```sh
tools/check.sh
# Or run individual steps (format, clippy, tests, docs, titles, android):
cargo test --locked
cargo clippy --all-targets --locked -- -D warnings
cargo fmt --check
```

Run against a temporary data directory when developing so your personal library and saves stay
untouched:

```sh
cargo run -- --data-dir /tmp/emuforge-dev --roms /path/to/test-roms
cargo run -- --cpu --data-dir /tmp/emuforge-dev --roms /path/to/test-roms
# Test mobile portrait or landscape touch UX directly on desktop with mouse-to-touch emulation:
cargo run -- --mobile --mouse-touch --size 412x915 --data-dir /tmp/emuforge-dev --roms /path/to/test-roms
```

## Headless UI verification (`--agent`)

`emuforge --agent` exposes a newline-delimited JSON protocol over stdin/stdout backed by
`forge_app::agent::AgentHost` and [`src/inspect.rs`](../src/inspect.rs):

- Inspect semantic element trees (`snapshot`), quantitative ASCII real-estate budgets (`layout`),
  multi-viewport matrices (`audit_matrix`), and 4-way gamepad focus reachability (`audit_nav`).
- Drive all four input methods (gamepad, keyboard, mouse, touch), launch real installed cores
  (`step_frames`, `game_input`), open the in-game pause menu, and capture raw or annotated PNGs
  (`render_png`).
- Automated regression tests in `src/inspect.rs` exercise all four shells (`DECK`, `KART`, `FOLIO`,
  `FORGE-01`) across desktop and mobile viewports on every `cargo test` run.

## Cameras and microphones without any

`--test-media`, also with `--agent`, puts a made picture (four colours and a bar that moves) and a tone that comes and
goes in place of this device's camera and microphone, which are never opened. emuserver's `tools/app-media-check.py` uses
it to play a room between the app and a browser. The Linux camera's tests have a driver of their own in place of the
kernel's (`src/camera/v4l2.rs`), and the macOS and Windows ones hand made samples of the system's to the code that reads
them.

## On an Android phone

Build the app with an id and a name of its own, so that it stands beside the one that you play with:

```sh
ANDROID_HOME=~/Android/Sdk ANDROID_INTERNET=1 ANDROID_SCAN=1 ANDROID_ROOM=1 \
    ../forge/tools/android-apk.sh frontend org.emuforge.frontend.dev "emuforge dev" dev.apk
```

`tools/phone-check.py` installs it, copies a small folder of games to it, goes through the landing, the
Systems sheet, the search and the settings of each theme, upright and on its side, and takes their
pictures. A copy of the app on the computer (`--agent`, at the phone's size) says where each button is.
It turns the screen back when it is done, and it sends nothing while another app is in front:

```sh
tools/phone-check.py --serial SERIAL --app-id org.emuforge.frontend.dev --apk dev.apk \
    --twin target/release/emuforge --roms FOLDER --out pictures
```

It does not check playing. Look at that by hand: the touch controls, leaving a game for the home screen
and coming back, and turning the phone during a game.

## Keeping generated docs and showcase screenshots in sync

- **Supported systems table:** whenever `CATALOG` in `src/cores.rs` changes, run:

  ```sh
  python3 tools/gen-docs-tables.py
  python3 tools/gen-docs-tables.py --check
  ```

- **Website theme showcase screenshots (`showcase/`):** org owners can regenerate all Dark and
  Light WebP captures and `showcase/manifest.json` against a local demo library (read-only) with:

  ```sh
  python3 tools/capture-showcase.py --roms ~/Roms --source-data ~/.local/share/emuforge
  ```

  The script runs inside a disposable sandbox copy of the data directory (stripping
  `credentials.toml`, forcing `online = off`, and blurring sensitive paths in settings views) so
  personal saves and API keys are never touched or exposed.

## Internationalization (i18n)

User-facing UI strings live in `assets/i18n/*.json` across 16 locales (`en`, `es`, `pt`, `fr`, `de`,
`it`, `nl`, `pl`, `ru`, `tr`, `vi`, `da`, `ja`, `zh-CN`, `zh-TW`, `ko`) and are accessed via
`crate::i18n::t` / `crate::i18n::tf`. On desktop and mobile, the default `Auto (System)` language
reads OS locale hints (`forge_app::locale::system_locales()`, overridable via `EMUFORGE_LANG=es-MX`
for testing) or an explicit `language = <code>` setting from **Settings -> Appearance -> Language**.

Whenever you add or change user-facing strings (including any clickable button, modal, context
menu, overlay, or new core setting ID in `src/core_settings.rs`):

1. Update all 16 JSON files in `assets/i18n/` with identical key names and `{placeholder}` variables.
   For new emulator core settings, add `core_setting.label.<id>` and `core_setting.desc.<id>` in
   `frontend` rather than modifying emulator core repositories.
2. If you added new CJK or Korean characters, rebuild the compact fallback font subset:

   ```sh
   python3 tools/subset_cjk.py
   ```

3. Run `python3 tools/check_i18n.py --scan-ui` and `cargo test` to verify 100% key parity,
   placeholder parity, `core_settings` coverage, font glyph coverage, and `emuforge --agent`
   multi-locale layout lints.

## The arcade

- **A game is known by its set's name**, which is its ZIP's. The core says which set a ZIP is, its full name and its
  parent; the id is made from the parent's name, so clones are versions of one game. A set that the core does not
  know is asked about again when the core's build changes.
- **Arcade games have a provider of their own** (**Settings -> Metadata -> Arcade Provider**), whatever the other
  systems' is: [Arcade Italia](https://adb.arcadeitalia.net) (`src/meta/arcade.rs`), which needs no account, or IGDB
  once its account is linked. Arcade Italia is asked by the set's name. It asks for one connection at a time and for
  its credit; the history's copyright line stays at the end of the description.
- **It drops a connection now and then.** A scan waits (3 s, then twice as long each time in a row), goes on with the
  next game after three tries, and ends only when a wait would be longer than a minute. Its strip says so, and why it
  ended.
- **Pictures:** a flyer is the cover. The banner is wide art that was made for the game, or else its marquee.
  **Settings -> Metadata -> Arcade Artwork** changes both for every game, and **Change Artwork** for one.
- **Offline title lists and blocked arcade pictures:** `assets/titles/*.tsv` and
  `assets/titles/arcade-no-pictures.txt` are checked in as an offline baseline and automatically
  refreshed from each emulator's `main` branch on every GitHub Actions build via
  `tools/sync-titles.py --from-github`. Locally, run `./harness sync-titles` (or
  `python3 tools/sync-titles.py --from-repos ..`) to update the checked-in copies from sibling
  emulator checkouts.
