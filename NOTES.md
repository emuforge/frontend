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

# Notes: the library (step 1 of `PLAN.md`)

What the first step of the real front end found (2026-12-03). forge's part is in its commit
`0d6df77`.

## forge-app's shell

A front end's own screen is a `forge_app::shell::View`: it draws itself into pixels of the
window's own size, and is told what the player does. forge-app has the window, the gamepads, the
keys, the mouse and touch, the same as in a game. `shell::run` shows one on the desktop, and
`Activity::show` on Android, where a game can then be played in the same window. Buttons are by
position (`Button`), and a touch that moves is a drag (`View::scroll`) rather than a tap.

**A game is played in the same window** (`View::game`), on the desktop as on Android. At first
the desktop started the same program again for each game (`--play`), as winit lets a process
make one event loop; the owner found the second window odd. Now the standalone app's handling
of its window is methods that say when the game ends (`App::on_window`, `App::turn`), so the
shell's event loop drives the game, which takes the window and gives it back. A crash in a core
now ends the front end too. `--play SYSTEM GAME` still runs one game alone.

**A test on a hidden screen read the owner's gamepad:** a held button started a game by itself
and closed the core's menu as soon as F1 opened it. forge-app now reads no gamepad when
`FORGE_NO_GAMEPADS` is set, and `drive.py` sets it.

## Identifying games

Each system's `identify` calls the same functions of the core's crates that its lab calls
(`src/identify.rs`), so the two cannot know a game differently. The core interface does not have
such a call yet; it comes with the C API, and then the front end asks the core.

- **No-Intro's and Redump's folders have the consoles' own files** (`[BIOS] ...`). Our cores need
  none, so the front end does not list them.
- **A set has many releases of one title** (three of one test program, in one folder). They are
  each a row for now. Grouping them under their title is to come: our ids group what is in the
  labs' lists, and a provider's groups (regvault's `game_group`) the rest.
- A file whose name starts with brackets (`[b] Name (Japan)`) has its name after them.
- NES and SNES games have no name of their own here: an NES file has none, and the SNES header
  is not read yet.

On the owner's machine, with SNES, 32X and Mega CD folders on a USB disk (5,576 files, most of
them ZIPs), the list was there at once, and about 1,400 games were identified in the first ten
seconds. That run was cut short, so the whole was not timed. Opened again, the library read no
game that it knew.

## What it costs

Measured on a hidden X screen (Xvfb), where OpenGL is software (llvmpipe): over ten seconds of
the home screen with nothing changing and a gamepad plugged in, the front end used 0.02 s of CPU,
with about 145 context switches a second over its 68 threads, and 154 MB of memory. Most of the
threads and memory are llvmpipe's, so these numbers do not say what it costs on a real GPU; that
is measured next, on the desktop and on a phone. **With a gamepad, the app looks at it 60 times a
second**, as gilrs and Android's sticks can only be read; without one, it sleeps until an event.

## Testing it

`tools/drive.py` in forge drives it on a hidden screen. Its `focus` step gives the keyboard to
the game's window, which a front end opens after the start:

```sh
../forge/tools/drive.py OUT wait:3 shot:home Return wait:6 focus F1 shot:menu -- \
    target/release/emuforge --data-dir /tmp/fe --folder "md=FOLDER"
```

## Open

- **The Android app was built but not run on a phone yet.**
- The SNES header's name, and grouping a title's releases.
- Keeping the screen awake while a game is played, on the desktop as Android does.
- What it costs on a real GPU and on a phone.

# Notes: versions, search and logos

What adding them found (2026-12-03). forge's part is in its commits `613a05f` and `c355125`.

## One entry for each game

A game's versions are one entry (`src/groups.rs`). Two versions are one game when they have the
same title in emuforge's lists, or the same name, from the list or from their files. **Both are
needed:** a version that is in the lists has the list's name and id, and another of the same game
that is not in them has only its file's name, so grouping by one key alone made two entries of
one game.

**Names that differ by region are not joined yet.** Our lists have the Japanese release of a game
as its own title when its name is another one, and record no other names for it (SNES: 17 titles
of thousands have any). Joining them needs a provider that groups a game's regions (regvault's
`game_group` and variants), which is step 2.

## Search

It is for a gamepad first: a keyboard on the screen, with A to type, B to delete, X for a space
and Start when done. forge-app's shell gives a view that takes text what is typed on a keyboard
(`View::typing`, `View::text`), and the keyboard's find key (`View::find`); the keyboard on the
screen goes as soon as a real one is used. Matching each word to the start of a word of the name
put "Marvel Super Heroes" before "Super Mario World" for "super mar", so names that start with
what was typed come first, then those that have it as it was typed.

## The icon on the window

Wayland has no icon of a window's own (winit 0.30 does not speak `xdg-toplevel-icon`, and KDE
shows the Wayland logo for an app it does not know): the desktop finds it by the window's app id,
in a desktop entry of that name. forge-app's `desktop` module gives every window its app's id, and
the icon on X11 and Windows; `--install-desktop` writes the entry and icon for the program that
runs (an AppImage's own file). Every emulator says what it is (`DESKTOP`), and the front end shows
the same icons on its tabs and cards. Not tested yet: the icon on the owner's KDE desktop, and on
X11.
