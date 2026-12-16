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
