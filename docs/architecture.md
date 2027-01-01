# Architecture and performance

emuforge is a single Rust codebase targeting Linux, macOS, Windows, Android, and iOS on top of
`forge-app` and `forge-c`. Its design prioritizes fast startup, massive-library scaling (10,000+
games), and near-zero idle CPU in both GPU-accelerated and pure-software rendering modes.

## Module layout

- **`src/front.rs`:** top-level `forge_app::shell::View` implementation coordinating the home
  library, Settings (`SetupView`), active game session (`Game`), and in-game pause menu (`InGame`).
- **`src/home.rs` and `src/shells/`:** library state, O(1) cached indices (`visible`, `tabs`,
  `favorites`, `system_counts`), input handling, and the four theme shells (`deck.rs`, `kart.rs`,
  `folio.rs`, `forge01.rs`).
- **`src/draw.rs` and `src/anim.rs`:** unified `Canvas` painter supporting both GPU display-list
  recording (`forge-app::ui_gpu` over OpenGL/GLES and Metal) and pure-CPU software rasterization,
  plus debounced GPU-only UI animations (`HomeAnim`).
- **`src/cores.rs` and `src/libretro.rs`:** 26-system `CATALOG`, dynamic `forge-c` core registry,
  stage-and-probe hub manifest updater (`Own` / `Stable` / `Nightly`), Unix `dlopen` pathname cache
  bypass, and optional desktop libretro host.
- **`src/server_client.rs`, `src/server_tls.rs`, `src/server_link.rs`, `src/server_files.rs`,
  `src/server_sync.rs`, and `src/access.rs`:** `emuserver` REST/SSE client, leaf certificate
  SHA-256 pinning, two-level Profile/App Key policy enforcement, 64 GiB LRU server cache, and
  block-cached HTTP Range disc streaming (`GameFiles` / `Streamed`).
- **`src/i18n.rs` and `src/docs_viewer.rs`:** 16-language localization catalog (with bundled Noto
  Sans CJK fallback subset) and on-demand Markdown documentation viewer backed by GitHub or
  `emuserver` (`/api/docs/{repo}/{path}`).
- **`src/library.rs`, `src/groups.rs`, `src/identify.rs`, `src/meta/`:** SQLite library storage,
  background ROM hashing, region/version grouping, and rate-limited metadata/artwork workers.
- **`src/game_menu.rs` and `src/controllers*.rs`:** theme-matched in-game pause overlays, savestate
  grid, live core settings, visual SVG controller remapping, and mobile touch layout editor.
- **`src/stream_play.rs`, `src/room_menu.rs` and `src/room_ui.rs`:** a game that plays from a paired server, in the
  app's own window: its room and sockets are opened off the window's thread, and it is a core like the others
  (`Opens::Loaded`) whose console runs by itself on `forge-stream`'s threads and decoder (`native::Auto`: the
  system's, through its FFmpeg, VideoToolbox or `MediaCodec`, where there is a good one, with openh264 to take over).
  A picture stays on the GPU on Android and, with VAAPI, on Linux: `MediaCodec`'s buffer or the surface's dma-bufs go to
  `Screen::hardware`, which draws them from there. `room_ui` is the room over a
  co-op game, laid out as SealSkin's collaboration room in the selected theme: a bar under the game with the games
  menu, the people, the stream's volume, the controllers the host drags onto people, everyone's tiles and the invite
  card, the chat docked at its right. Someone whose decoder does not take the stream's encoder, or its full color, is
  tagged on their tile and in the People list, and reads why over the game; the host chooses another. When a server
  advertises WebTransport, `front_server` runs `stream_play::probe_server_async` in the background on server sync to
  verify real QUIC/UDP reachability (`forge_stream::native::wt::probe`), exposes the **Transport** setting only on
  devices that pass, honors the persisted `stream_transport` preference on direct launches and co-op joins, swaps the
  media link live via `Stream::swap_media`, and tags WebSocket fallback participants (`WS` / `WebSockets`) on their
  co-op tiles and in the People list. `stream_play` tells
  the room what the app decodes (`native::decodes`, asked once on a thread of its own), and again when the stream's
  format gives no picture (`Measured::refused`); a stream that this app hosts goes on in a format that it decodes. A tile shows a camera's
  picture (`set_face`), stays open for one that the page plays under the bar (`set_live`), or has the name's initial.
  The bar asks to be drawn again only when something that it shows changed. In the app the GPU keeps it as a display
  list, and a camera's next picture is only uploaded, to the texture of the one before (`RoomUi::pictures`); without a
  GPU, and in the page, it is painted. It is the same in the app
  (forge-app's `shell::GameBar`) and the page. `core_settings::set_stream_decodes` holds the Streaming settings to
  what this player decodes (forge-stream's `caps`).
  `stream_hud` is the app's stats overlay, drawn as the page's.
- **`src/room_capture.rs`, `src/camera.rs`, `src/room_media.rs` and `src/voice.rs`:** cameras and
  microphones in a room, in the format of `forge_stream::room`, as the browser's. `room_capture` has this device's: a
  thread that opens and closes them, one that encodes the sound (Opus), and the camera's own, which encodes its pictures
  (openh264). Its `Outbox` holds what waits for the room's socket, and leaves out pictures before sound. `camera` has
  one small module for each system behind the `Camera` trait; microphones are forge-app's `mic`. `room_media` decodes the
  others' pictures, `voice` plays them on a sound output of their own, each through a jitter buffer that follows the
  sender's clock, and says who speaks by SealSkin's measure. `room_media` decodes with
  openh264 on every system: for pictures this small, VAAPI and `MediaCodec` take more processor time than it does
  (forge-stream's `cameras` example measures it).
- **`src/inspect.rs`:** zero-rasterization semantic UI inspector powering `emuforge --agent`.

## Permanent performance invariants

These rules are documented in [`AGENTS.md`](../AGENTS.md) and guarded by automated unit tests:

1. **Zero idle wakeups:** once toasts and GPU animations settle, `Front::next_wake()` returns
   `None` and the event loop blocks cleanly until user input or a worker notification arrives.
2. **O(1) library rendering:** `Home` caches `visible`, `tabs`, `favorites`, and `system_counts`
   behind a generation counter (`massive_library_10k_cached_lookups_are_o1` verifies 10,000-game
   lookups stay constant-time).
3. **Zero per-frame disk I/O or eager SVG decode:** cover/hero/logo textures, mip levels, and
   emulator text wordmarks (`OnceLock` cache in `src/style.rs`) are decoded once on demand and
   reused by `Arc<Image>`.
4. **Batched GPU UI with true per-pixel alpha feathering:** `forge-app`'s OpenGL and Metal UI
   shaders merge compatible primitives into minimal instanced batches, reuse VBO rings, and
   feather frameless hero edges in the fragment shader without multi-pass blur or scrim overlays.
5. **Fast pure-CPU mode (`--cpu`):** animations snap immediately, expensive GPU-only effects
   (`shadow`, `glow_outline`, `radial_glow`, blur) are skipped, and row/gradient spans use tight
   integer blending loops.
6. **Zero-allocation audio and idle gamepad sleep:** `forge-app`'s cache-line-padded batched audio
   ring avoids per-sample atomics, and gamepad hot-plug scanning sleeps at 2 Hz when no pads are
   connected.
