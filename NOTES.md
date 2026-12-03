# Notes: the first version

What each step of the first version showed, and what the cores and forge needed for it
(2026-12-02). forge's part is in its commit `37b5f87`; each emulator pins it, and `cores` pins
each emulator.

## The contract between a core and a front end

Each emulator's app (`apps/<name>`) is a library now, as xbemu's was first:

- `pub static EMULATOR: Emulator`, what it is;
- `pub static CORE: Core` (forge-app's `standalone::Core`): the emulator and how its games are
  opened (`Opens::Files`, `Opens::Discs` or `Opens::Paths`), so that a front end opens a game the
  way the emulator's own app does. n64emu makes its `Emulator` when it starts (its settings list
  the GPUs), so it has `pub fn core() -> Core` instead; the front end asks every system for its
  core through a function, so both kinds fit;
- the desktop `main`, and `android_main` behind a Cargo feature `activity` (on by default). Five
  `#[unsafe(no_mangle)] android_main`s in one library would be the same symbol five times, so
  the front end takes each app with `default-features = false`.

`Core` and `Opens` are forge-app's public types now; they were private.

## forge-app: one game after another in one activity

`standalone/android.rs` was one function that read the game from the intent, ran it and ended.
It is an `Activity` now (exported from `forge_app::standalone` on Android):

- `Activity::new(app, level)` takes the activity: its Java VM, its data folder and log, and the
  screen kept on.
- `Activity::play(core, args)` runs one game with the command line's arguments until the menu's
  Quit, and says how it ended (`Ended::Quit`, `Failed(why)` or `Destroyed`). The window stays:
  a game that starts while there is one takes it at once.
- `Activity::pick(&mut List)` shows a list until a row is picked, with a gamepad or a tap.
- `Activity::finish()` ends the activity. The standalone apps call it when their game ends:
  before, `android_main` returned and the process stayed, with "spurious JVM callback" errors in
  the log (both port agents saw it).

The standalone apps' `android_main`, `android_main_with_discs` and `android_main_with_paths` are
these: `Activity::new`, one `play`, `finish`. The desktop did not change.

The input of the activity is read by one function for both the game and the list
(`activity_input`), which tells the gamepads and says what else an event was (Back, a tap and
where).

## forge-menu: a list

`forge_menu::List` is a list of rows to pick from, in the menu's look (its grid, font and
colours): text on the left and a shorter text on the right (the system), the chosen row, pages
of `MOST_ROWS`, a note under the rows, and `row_at` for a tap. It is data and knows no window.
`Video::overlay_dot_at` says which dot of the overlay a point of the window is, for the tap.

## Versions both ways

The front end takes each emulator at the commit that `cores` pins, checked out beside it
(`tools/checkout.sh`), and every one is built against the forge that `cores` pins (`[patch]` in
`Cargo.toml`). snesemu's workspace pins two forge revs (its own and `3de3701`,
which snes-nec-gpl shares): the patch makes one forge-state of them, and it builds. snesemu's NEC
chips also need snesemu's own `[patch]` for `snesemu-core`, which a workspace's patches do not
pass on to whoever depends on it: the front end repeats it.

**One drift was not additive:** forge-app's `Input` got a field (`pressure`), so n64emu's tests,
which wrote an `Input` out in full, needed `..Input::default()`. A core that builds its structs
with `..Default::default()` survives such a change; forge's notes for core authors should say so.

## n64emu and xbemu: memory for compiled code

xbemu's executable memory for its AArch64 recompiler (a memfd mapped twice, writable at one
address and executable at another, and the caches synced) is forge's `forge-jit-memory` now, and
n64emu's Cranelift JIT uses it too: its `compile_error!` on every host but x86-64 is gone. Their
JIT tests that compare compiled code with the interpreter pass on the phone. n64emu's caches of
hot code and shaders go through `Start::folder` now: on Android there was no folder for them
before. Its RDP needs Vulkan 1.1 compute with 8-bit storage; how Mali runs its shaders is known
only once a game runs.

## The games

One folder per system (`games/nes`, `games/snes`, `games/md`, `games/n64`, `games/xbox`), and the
folders in them one level down. The kinds of files come from each core (`Emulator::files`, with
`.zip` for cores that read files whole and `.cue`, `.chd` and `.zip` for discs). A track that a
`.cue` names is not listed as a game.

**The games are in the app's own folder** (`Android/data/org.emuforge.frontend`), which Android
deletes with the app: update it with `adb install -r`, never by uninstalling it. A picker with
the system's folder access (SAF) is for later.

## The file picker, and signing

The emulators' own apps ask for a game with the system's file picker when they are started
without one (forge's `ForgeActivity`, a few lines of Java beside NativeActivity). Android lets
an app read a picked file only through the picker's grant: opening it again by any path, even
`/proc/self/fd`, is refused. So forge opens such a file through the grant each time
(`forge_disc::opened`), read only, and the app asks for no permission. "All files access" would
have worked too, but it is all files, written as well as read. xbemu opens its disc images
itself, so its picker cannot open them yet.

Taps do nothing in a game until there are touch controls; Back and the gamepad's home button
open the menu.

Every APK is signed with emuforge's key for apps installed by hand (the organization's
`EMUFORGE_KEYSTORE_BASE64` and `EMUFORGE_KEYSTORE_PASSWORD`), only for a push to `main`, so that
one pre-release updates another. A build anywhere else gets a key of its own.

## Open

- Each core played on the phone from the list, by the owner.
- The keyboard and mouse on Android, and unplugged pads (forge-app, as before).
- Taps cannot page through a list longer than one page yet; a gamepad can (left and right).
