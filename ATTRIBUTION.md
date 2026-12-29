# Credits

**This build is GPL-3.0-only** (`COPYING`), as it links mdemu, which is GPL-3.0-only. It has every
emuforge core in it, and each core keeps its own licence: nesemu and xbemu are GPL-3.0-or-later,
snesemu, n64emu and forge are MPL-2.0 (snesemu's app links GPL-3.0-or-later chips), and mdemu is
GPL-3.0-only. A package has each core's `COPYING`, its `ATTRIBUTION.md` and the licences of what it
was ported from in `licenses/<core>/` (`tools/collect-licenses.sh` puts them there).

## The cores

- **nesemu** is a port of **Nestopia** (Nestopia JG), by **Martin Freij**, the **Nestopia UE
  contributors** and **Rupert Carmichael**.
- **snesemu** is our own, from public documentation: above all **fullsnes** by **Martin Korth
  (nocash)**, the **Super Famicom Development Wiki** (from **anomie's** documents), the **SNESdev
  Wiki**, and others. The SPC7110's decompression is a port of **neviksti's** code. Its apps have
  the DSP-1 to DSP-4 and ST010 chips of **StackBlender** (snes-nec-gpl).
- **mdemu** is a port of **jgenesis** by **jsgroth** and its other authors; its boot code for the
  Mega CD and the 32X is its own.
- **n64emu** is our own, from **n64brew.dev** and **NEC's** VR4300 manual, among others. Its RDP is
  a port of **paraLLEl-RDP** by **Hans-Kristian Arntzen (Themaister)**, its RSP of **ares'** by
  **Near, Giovanni Bajo, invertego** and others, and the 6105 chip's answer of **X-Scale's**
  algorithm.
- **xbemu** is written from **xbased**, which comes from **hakuX** and **xemu** (with **QEMU** and
  **Hatari**'s DSP56300).

Each core's own `ATTRIBUTION.md` names everybody whose work it rests on, in full.

## What the front end has

- **forge** (MPL-2.0): the app, the cores' menu, the window, and libretro's types from `libretro.h`
  (MIT, The RetroArch team). The menu's font is from `font8x8` by **Daniel Hepper**, in the public
  domain.
- **Noto Sans**, **Noto Sans CJK**, **Noto Sans Mono**, and **Noto Serif**, by **Google** (and **Adobe** for Noto Sans CJK), under the SIL Open Font License 1.1 (`assets/fonts/OFL.txt`).
- **Phosphor Icons**, by **Phosphor Icons**, under the MIT License (`assets/fonts/Phosphor-LICENSE.txt`).
- **PromptFont**, by **Yukari "Shinmera" Hafner**, under the SIL Open Font License 1.1 (`assets/fonts/PromptFont-OFL.txt`).
- **SealSkin** (MPL-2.0), by the **Selkies project** and **LinuxServer.io**: a room's layout, and the measure of who speaks in it
  (`src/voice.rs`).
- **Selkies** ([`selkies-project/selkies`](https://github.com/selkies-project/selkies), `ee2d3e7ae`, MPL-2.0), by the **Selkies project** authors: camera capture and color-handling improvements in `src/camera.rs`, `src/camera/mediafoundation.rs`, and `src/camera/v4l2.rs`.
- **SQLite**, in the public domain.
- The **Selkies** logo (`assets/third-party/selkies.svg`), by the **Selkies project**
  (MPL-2.0), shown under the Streaming settings of a game streamed from emuserver, which streams
  through [Selkies](https://selkies.io/).
- The other logos are emuforge's and each emulator's own.
- The Rust crates it is built with are listed, with their licences, by `cargo tree` and
  `Cargo.lock`.

They have no part in emuforge: please report problems to emuforge, and not to them.
