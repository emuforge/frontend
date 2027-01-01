# emuforge frontend documentation

**emuforge** is a single, lean application that discovers your game library, dynamically loads and
updates emuforge's Rust cores over the `forge-c` v0.2 C ABI, and provides four switchable desktop
and mobile interface themes. It is also the reference integration showing how any third-party
frontend can host emuforge cores with low memory overhead and near-zero idle CPU.

The frontend is licensed under **MPL-2.0** (`COPYING`), with full third-party notices in
[Attribution](../ATTRIBUTION.md).

## Start here

- **Players:** begin with [Getting started and using](using.md) to add your ROM folders, pick a
  theme in [Themes and layouts](themes.md), and configure gamepads or touch controls in
  [Controls and touch overlay](controls.md).
- **Library and saves:** see [Library, metadata and artwork](library.md) for ROM identification,
  artwork sources, and offline behavior, and [Saves and savestates](saves.md) for how battery saves
  and savestate slots are shared with standalone emulators.
- **Your own server, disc streaming, and co-op:**
  [Connecting to emuserver](using.md#connecting-to-emuserver) explains key auth, on-demand disc
  streaming, remote video streaming (WebSockets and WebTransport), and
  [Live co-op rooms](using.md#live-co-op-rooms), alongside
  [emuserver's guide](https://emuforge.org/server/docs/coop/).
- **Supported systems:** see [Supported systems and cores](systems.md) for all 26 official emuforge
  systems, recognized folder names, and file extensions.
- **Frontend integrators and contributors:** read [Integrating emuforge cores](integrating.md) to
  build your own frontend on `forge-c`, [Architecture and performance](architecture.md) for the
  rendering and caching invariants, and [Development and testing](development.md) for local builds
  and the `--agent` headless test harness.
