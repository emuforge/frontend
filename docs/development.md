# Development and testing

## Building and running locally

Requires Rust `1.100.0` (selected automatically by `rust-toolchain.toml`). On Linux, install ALSA
and udev development headers (`libasound2-dev libudev-dev` on Debian/Ubuntu):

```sh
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

## The arcade

cabemu's system is behind the `arcade` feature, which is off until cabemu has a stable release. Everything
else of it is always built and tested.

```sh
cargo run --release --features arcade -- --data-dir /tmp/arcade --folder arcade=/path/to/sets
```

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
- **Pictures that are never shown:** `assets/titles/arcade-no-pictures.txt` has the names in cabemu's
  `apps/cabemu-lab/not-listed.tsv`. Keep the two the same.

To switch it on for everyone, once cabemu has a stable release and its core is small enough for a phone (it was 18 MB
packed in December 2026, where all of the others together were 30 MB):

1. Add `default = ["arcade"]` to `[features]` in `Cargo.toml`.
2. Move the entry from `ARCADE` into `CATALOG` in `src/cores.rs`. The tools read it there: the docs' tables
   (run `tools/gen-docs-tables.py`), and the cores that go into the Android and iOS packages
   (`tools/fetch-android-cores.sh`, `tools/fetch-ios-cores.sh`).
3. Add Arcade Italia to the providers in `docs/library.md`.
