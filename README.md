# emuforge front end

**Every emuforge core in one app.** This is the first version, for Android: a list of the
games it finds, and each game runs in its core. The menu's Quit comes back to the list. It has
no artwork, store or settings screen of its own: everything in a game is its core's own app
([forge-app](https://github.com/emuforge/forge)), with the same menu, settings, controls, saves
and savestates as that emulator's standalone app.

| System | Folder | Core | Files |
|---|---|---|---|
| NES | `games/nes` | [nesemu](https://github.com/emuforge/nesemu) | `.nes`, `.zip` |
| SNES | `games/snes` | [snesemu](https://github.com/emuforge/snesemu) | `.sfc`, `.smc`, `.zip` |
| Mega Drive, Mega CD, 32X | `games/md` | [mdemu](https://github.com/emuforge/mdemu) | `.md`, `.gen`, `.smd`, `.bin`, `.32x`, `.cue`, `.chd`, `.zip` |
| Nintendo 64 | `games/n64` | [n64emu](https://github.com/emuforge/n64emu) | `.z64`, `.n64`, `.v64`, `.zip` |
| Xbox | `games/xbox` | [xbemu](https://github.com/emuforge/xbemu) | `.cci`, `.iso`, `.xiso` |

The list on the phone says each folder's kinds, from the cores themselves. No core needs a BIOS
or any other file of a console's maker.

## Playing

- **Games** go in the app's folder on the phone's shared storage, one folder per system:
  `Android/data/org.emuforge.frontend/files/games/<folder>`. A disc with its tracks can be in a
  folder of its own there; the tracks that a `.cue` names are not listed as games.
- **Pick a game** with a gamepad's D-pad or left stick and A, or tap it.
- **In a game,** Back, a tap on the screen or the gamepad's home button opens the core's menu.
  Its Quit goes back to the list.
- **Each core's data** (settings, controls, saves, savestates) is in its own folder beside
  `games`, named as the core is (`nesemu`, `snesemu`, `mdemu`, `n64emu`, `xbemu`), and the log of
  the last run is `log.txt`.

## Building

**It is an alpha.** Every commit to `main` has a pre-release with the APK
(`emuforge-<commit>-arm64-android.apk`), signed with emuforge's key for apps installed by hand.
Install it with `adb install -r`, or open it on the phone. Update it the same way, never by
uninstalling it first: Android deletes the app's folder, games and saves included, with the app.

To build it yourself, it needs forge and the five emulators beside it, at the commits that
`cores` pins (`tools/checkout.sh` checks them out; `./harness sync` lays them out the same way),
the Android NDK, `cargo-ndk` and the `aarch64-linux-android` target of the toolchain in
`rust-toolchain.toml`:

```sh
tools/checkout.sh
../xbemu/tools/fetch-deps.sh   # once: xbemu's third-party C sources
../forge/tools/android-apk.sh frontend org.emuforge.frontend emuforge target/android/emuforge.apk
adb install -r target/android/emuforge.apk
```

CI builds it with forge's `release/build-android.sh`, as every emulator's app is built.

**One forge for every core.** The front end takes each emulator at one commit, and builds all of
them against one forge (the `[patch]` in `Cargo.toml`): a core's console, written against one
forge-app, is not the same as another's. A core that still builds against a forge a little
newer than its own pin has survived the drift. `NOTES.md` says what was found on the way.

## Licence

**This build is GPL-3.0-only** (`COPYING`), because it links mdemu, which is GPL-3.0-only.
nesemu and xbemu are GPL-3.0-or-later; snesemu, n64emu and forge are MPL-2.0, which combines
with the GPL; snesemu's app links chips under the GPL-3.0-or-later. That is only this build's
licence: each core keeps its own, and other front ends can combine them differently.

## Credits

Each core's `ATTRIBUTION.md` names everybody whose work it rests on, in full. The people behind
each core are:

- **nesemu** is a port of **Nestopia** (Nestopia JG), by **Martin Freij**, the **Nestopia UE
  contributors** and **Rupert Carmichael**: [nesemu's credits](https://github.com/emuforge/nesemu/blob/main/ATTRIBUTION.md).
- **snesemu** is our own, from public documentation: above all **fullsnes** by **Martin Korth
  (nocash)**, the **Super Famicom Development Wiki** (from **anomie's** documents), the
  **SNESdev Wiki**, and others. The SPC7110's decompression is a port of **neviksti's** code. Its
  apps have the DSP-1 to DSP-4 and ST010 chips of **StackBlender** (snes-nec-gpl):
  [snesemu's credits](https://github.com/emuforge/snesemu/blob/main/ATTRIBUTION.md).
- **mdemu** is a port of **jgenesis** by **jsgroth** and its other authors; its boot code for the
  Mega CD and the 32X is its own: [mdemu's credits](https://github.com/emuforge/mdemu/blob/main/ATTRIBUTION.md).
- **n64emu** is our own, from **n64brew.dev** and **NEC's** VR4300 manual, among others. Its RDP is
  a port of **paraLLEl-RDP** by **Hans-Kristian Arntzen (Themaister)**, and its RSP of **ares'** by
  **Near, Giovanni Bajo, invertego** and others: [n64emu's credits](https://github.com/emuforge/n64emu/blob/main/ATTRIBUTION.md).
- **xbemu** is written from **xbased**, which comes from **hakuX** and **xemu** (with **QEMU** and
  **Hatari**'s DSP56300): [xbemu's credits](https://github.com/emuforge/xbemu/blob/main/ATTRIBUTION.md).
- **forge** (MPL-2.0) is the app, the menu and this list. Its font is from `font8x8` by **Daniel
  Hepper**, in the public domain.

They have no part in emuforge: please report problems here, and not to them.

## How it was made

People and AI agents (Claude) wrote it together, as everything in emuforge is made
([the harness](https://github.com/emuforge/harness)).
