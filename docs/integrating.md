# Integrating emuforge cores

**emuforge frontend is intentionally built as a clean, working reference for third-party frontend
integrators.** Everything it uses to discover, download, load, configure, and run emuforge cores is
public, permissively licensed (MPL-2.0), and shared in [`forge`](https://github.com/emuforge/forge)
with zero private hooks.

If you are building a launcher, handheld OS, Steam-like Big Picture shell, or web app, you can
integrate every emuforge emulator using the same three building blocks.

## 1. Discover and download cores from the hub manifest

All official emuforge builds are indexed in a single static JSON manifest:

```text
https://emuforge.org/hub/api/v1/manifest.json
```

Each emulator entry exposes its `stable` and `nightly` releases along with per-platform `forge-c`
shared library downloads (`x86_64`/`aarch64` Linux glibc & musl, macOS universal/arm64, Windows
`x86_64`/`arm64`, Android `arm64`/`x86_64`, iOS `arm64`, and `wasm32`) and their SHA-256 checksums.
See [`src/cores.rs`](../src/cores.rs) for a complete implementation of:

- Resolving the active platform + libc (`glibc` vs `musl` on Linux)
- Preferring `stable` with automatic fallback to `nightly` (and optional local `own-cores/`
  overrides)
- Verifying SHA-256, staging and probing before commit, and bypassing Unix `dlopen` pathname caches
  when updating libraries in place
- Hot-swapping updated core libraries without restarting the frontend process

## 2. Host cores via the `forge-c` v0.2 C ABI

Every emuforge emulator ships a standard native library exporting the `emuforge_*` v0.2 C ABI
(defined in `forge-c`), alongside `retro_*` libretro exports where applicable. Outside of
standalone mode, **your frontend is always in charge**:

- **Zero work on load:** `dlopen` / `LoadLibrary` starts no threads, touches no files, and opens no
  devices until your frontend explicitly creates a core instance.
- **Self-describing metadata (`emuforge_hello`):** the core reports its canonical system ID,
  accepted extensions, display geometry, audio sample rate, logical controller layout, controller
  SVG artwork, and structured settings schema as data.
- **Live settings as data:** cores never read or write their own settings files when hosted; your
  frontend renders UI from the schema, pushes updates immediately, and is told which changes
  require a reset.
- **Shared save compatibility:** point the core at the standard per-emulator data folder if you
  want saves to interoperate seamlessly with standalone emuforge apps.
- **Zero-overhead stepping:** frame presentation, batched lock-free audio rings, and input
  snapshots avoid per-frame heap allocations. See `forge-c` and
  [`guides/frontends.md`](https://github.com/emuforge/harness/blob/main/guides/frontends.md) for
  the full C ABI specification and test suite.

## 3. Alternative integration modes

| Integration mode | Best for | Entry point |
|---|---|---|
| **`forge-c` v0.2 C ABI** *(recommended)* | Native frontends (Rust, C/C++, C#, Swift, Kotlin) | Load `lib<id>_libretro` / `lib<id>_core` dynamically via `emuforge_*` |
| **Subprocess `--core` JSON channel** | Process-isolated launchers (crash containment) | Spawn `<id> --core` and speak newline-delimited JSON on stdin/stdout |
| **libretro adapter** | Existing RetroArch / libretro frontends | Load `<id>_libretro.{so,dylib,dll}` with its `.info` |
| **WebAssembly (`wasm32`)** | Browser frontends and web demos | Load `<id>.wasm` (zero host imports) + `emuforge-wasm.mjs` |

## Keeping your frontend as lean as the cores

emuforge's own frontend follows strict performance rules so the UI never competes with emulation or
drains handheld batteries:

- **Event-driven redraws:** sleep completely when idle; schedule wakeups only while an animation,
  toast, or background worker tick is active.
- **O(1) cached views:** maintain dirty-flagged visible/tab/favorite indices instead of filtering
  the full library on every paint.
- **Zero disk I/O in draw paths:** decode artwork and rasterize emulator wordmark SVGs lazily once,
  never on the render loop.
- **Hardware-accelerated UI with clean CPU fallback:** batch UI primitives into minimal draw calls
  on OpenGL/Metal and degrade cleanly to software rendering when no GPU is present.

See [Architecture and performance](architecture.md) for the concrete implementation patterns in
this repository.
