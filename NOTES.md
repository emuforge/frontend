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

# Notes: settings, folders and a screen that stays awake

What adding them found (2026-12-03). forge's part is in its commits `5b087c7`, `c6495fe` and
`4291197`.

## The settings file

**`settings.txt` in the data folder** has every setting of the front end, a line for each
(`src/settings.rs`). A line that this version does not know is kept as it was, so another part of
the app can keep its own there, and a newer version's lines survive an older one.

| Line | Values | Default |
|---|---|---|
| `view` | `list`, `tiles` | `list` |
| `regions` | regions by `,` (`world`, `usa`, `europe`, `japan`, `uk`, `canada`, `australia`, `germany`, `france`, `spain`, `italy`, `korea`, `brazil`, `asia`) | `world, usa, europe, japan` |
| `fullscreen` | `on`, `off` | `off` |
| `online` | `on`, `off` | `on` |
| `folder` | a system's folder name, a space, and a path or an Android tree's address (`content://...`) | none |

**`online` is the switch for every lookup on the network** (regvault, Hasheous, the hub): whatever
looks games up reads it (`Settings::read(data).online`, or `settings::ONLINE` for its name) and
asks nothing when it is `off`. Its default is `on`, as the plan has regvault as the default
provider. The settings screen calls it "Look up games online".

The folders were in `folders.txt` before. When there is no `settings.txt`, they are read from
there; the first change writes `settings.txt`, and `folders.txt` is left as it was, so an older
build still finds its folders. `--folder` on the command line writes to `settings.txt`.

## The settings screen

Start opens it (Space on a keyboard, and a "Settings" button on the top bar). **Start played the
chosen game before, as A does**; it was the one button that did nothing of its own, so it opens
the settings now, as Start does in many games. The pages are each system's folders, the order of
regions, and switches for the view, fullscreen and online lookups. A change applies at once:
the library looks in the folders again (`Library::rescan`) and the home screen groups its games
again, without a restart.

**What is shown is apart from how it is drawn.** `src/setup.rs` has the pages, their rows and
what each press does, and draws nothing; `src/setup_view.rs` draws them; `src/browse.rs` is the
folder browser, and draws nothing either. **Every colour, size, kind of text and place is in
`src/theme.rs`**, which the home screen's colours come from too, so another layout can draw the
same rows and a theme can be a setting later. `src/front.rs` joins the home screen and the
settings into the one view that forge-app's shell shows.

**The folder browser** starts at the home folder, shows the folders in the open one and how many
of the system's games are right in it, and above `/` has places: home, the drives under
`/media/$USER`, `/run/media/$USER` and `/mnt`, and the whole computer. While it is open, the keys
that type are text (a path from `/` or `~`, or the start of a folder's name), as in the search;
arrows, Enter, Backspace and Escape still move, open and go up. A folder that cannot be opened
says why in words, and the browser stays where it was.

**The library looks again** by listing every folder again: a new game is listed at once and
identified on its thread, one that is gone is not listed, and what was known of every game stays
known (`library.sqlite` is by path, size and time of change). A thread that was still
identifying stops at its next game, and what it had not done is listed again.

## Android: folders through the system's picker

Android lets an app read the rest of shared storage by paths only with "all files access", which
is every file, written as well as read. **The system's folder picker (`ACTION_OPEN_DOCUMENT_TREE`)
gives one folder, read only, and the app keeps that permission** when it starts again
(`takePersistableUriPermission`). So:

- forge's activity (`ForgeActivity.java`) has the picker, the listing of a folder's documents and
  the opening of one (`listDocuments`, `openDocument`), and gives a grant back (`releaseFolder`);
  forge-app's `Activity::pick_folder` and `standalone::documents` call them from Rust, from any
  thread. The shell asks a view whether it wants the picker (`View::pick_folder`).
- **A picked folder has a path of its own in the app** (`/picked/<hash>-<name>`, `src/places.rs`),
  under which forge opens every file through the grant (`forge_disc::opened::provide_folder`). So
  the library, the identification of games, a `.cue`'s tracks and the cores read it as any other
  folder, and nothing else had to change. xbemu reads a disc image through forge's opener, which the
  front end sets before it reads a disc's header too.
- Removing the folder in the settings gives its grant back, unless another system has it.

**This was built and not run: no phone was connected.** What a phone has to show: the picker opens
from Add a folder, the folder's games are listed and identified, a game in it plays (above all a
disc with its tracks, and an Xbox image), and the folder is still there after the app starts
again. A provider that only streams (a cloud's) gives no file that can be read at any place, so
its discs may not be readable.

## A screen that stays awake while a game runs

**forge-app keeps the screen awake while a game runs** (`awake.rs`), so every emulator's app and
the front end have it: not while the game waits in its menu, has stopped with an error or has
ended, and never in the front end's own screens.

- **Linux:** the desktop's `org.freedesktop.ScreenSaver.Inhibit` on the session's D-Bus, on
  Wayland and X11 alike. KDE Plasma has it (seen below); other desktops were not checked. It is spoken over the bus's socket by a small
  client in forge-app, as forge-pulse speaks to PulseAudio: no D-Bus library is linked, and the
  bus is first used when a game first runs, on a thread of its own so that a slow bus never holds
  up a frame. The desktop lets go when the connection closes, so a crash leaves nothing behind.
  winit 0.30 does not speak Wayland's own idle-inhibit protocol, and speaking it beside winit needs
  a Wayland client library of the app's own; the D-Bus interface needs none, and covers X11 too.
- **Android:** the window's `FLAG_KEEP_SCREEN_ON`, now only while a game runs. Before, the
  activity kept the screen on all the time, the home screen included.
- **Windows:** `SetThreadExecutionState`. **macOS:** an IOKit assertion that keeps the display on.
  Neither was built: forge's CI builds Linux and Android only, and their targets are not
  installed here. Both were type-checked alone (`rustc --emit=metadata`), without linking.
- `FORGE_NO_AWAKE` turns it off, and `tools/drive.py` sets it: a test on a hidden screen is not on
  the desktop of the person at the computer. `FORGE_NO_AWAKE=` (empty) lets a test check it.

**Seen on KDE Plasma 6 on Wayland, without a window:** forge-app's `awake` example asked, and
KWin passed it on to PowerDevil (`AddInhibition` on its bus, and `ReleaseInhibition` when it let
go). PowerDevil counts an inhibition about five seconds after it is asked: its
`HasInhibition(4)` (screen settings) was false at 2 and 4 seconds, true at 6 and 8, and false
again a second after the release. Then a game (Mega Man 2 in nesemu, through `emuforge --play`) on
a hidden screen with `FORGE_NO_AWAKE=`: true from about 5 seconds after it started, false within
a second of F1 opening the menu, true again about 5 seconds after F1 closed it, and false a second
after the app ended.

```sh
cargo run -p forge-app --example awake -- 10    # in forge; meanwhile:
busctl --user call org.kde.Solid.PowerManagement /org/kde/Solid/PowerManagement/PolicyAgent \
    org.kde.Solid.PowerManagement.PolicyAgent HasInhibition u 4
```

**What only the owner can check:** that the screen really stays on through the desktop's idle
time while a game is played with a gamepad in a window, and dims again after it in the menu; the
same on GNOME or another desktop; and on a phone.

## Testing it

On a hidden screen (`tools/drive.py`) with a data folder of its own: Space opened the settings,
Enter the NES's folders, Add a folder the browser at home; the test games' path was typed, Enter
went there ("3 games right here"), and Enter on "Use this folder" added it. The NES's three
games were on the home screen when the settings closed, and `settings.txt` had the folder. A
second run asked to remove it (Keep first, Remove in red when chosen), moved Japan up in the
regions, and turned online lookups off; the file had both.

## Open

- **The Android picker and folders, on a phone** (above).
- The screen kept awake, as the owner sees it on the desktop and on a phone (above).
- A theme as a setting, once there is a second one.
- The home screen's sizes and places in the theme, as it is drawn again.
- The on-screen keyboard for typing a path with a gamepad: the browser is driven by folders now.

# Notes: the core interface, and the menu over a game

What building emuforge's core interface found (2026-12-03): the session, the control messages
over a Unix socket and `--core`, and the front end's own menu over a game. forge's part is in its
commit `1090f67`, and the specification in the harness's `guides/frontends.md` ("The session and
its control").

## The session

The standalone app was one struct with the game, the console, its saves, slots, settings and
controls, and the window, sound, gamepads and menu around them. What is not the window, the
devices or the menu is forge-app's `session::Session` now: one game that runs. The standalone
app, a game played in the front end, `--core` and (next) the C API all use it, so they cannot
differ in what a save, a slot or a setting is. A setting says whose it is: the core's own (the
console's) or the app's (fullscreen, aspect, VSync, frame rate on screen, volume, rumble), which
belong to whoever has the window, the sound and the gamepads.

## The calls

Everything that can be done with a running game is a call of `control::Control` (Rust), with the
same names as JSON (`control::answer`). The standalone app implements it, and the front end's menu
uses it: **the menu can do nothing that a program cannot.** A program reaches the same calls by a
Unix socket (`--control[=PATH]`, the user's only, never a network port) or, for a front end that
launches the core, by `--core` on standard input and output.

- `set` first named its setting with `id`, which is also the call's own id: a client that numbers
  its calls overwrote it. It is `setting` now.
- A call lands at the app's next turn: the socket's threads wake the app, which answers on its own
  thread. A stepped console used to treat any wake-up as "a new picture", and would have run an
  extra frame for each call; only a console that runs by itself takes one as a frame now.
- **What was tested** (hidden screen, `tools/drive.py`, Metroid and Mega Man 2 in nesemu, built
  into the front end): over the socket, `hello`, `info`, `settings`, `set`, `save_state` with its
  event, `screenshot` (a PNG of the game alone, checked by looking at it), `paths`, `pause` and
  `resume` with their events, `load_state`, `read_memory` (nesemu has no memory regions yet:
  `not_supported`), `slots` and `quit`. With `--core`, two games one after the other in one process
  (`load`, `unload`, `load`), `set` of `show_fps` seen on the second game's picture, and no file
  written in the data folder. forge's tests cover the calls and the socket without a window.

## The menu over a game

**It is the front end's own,** in its look (`src/game_menu.rs`), and the core's menu is never
shown. forge's shell asks the view for it (`View::game_menu`, a `GameMenu`): the menu's keys and
`guide` (and Back on Android) open it, the game is held, and the menu draws itself over the whole
window, which forge-app shows over the game. What it shows is data (`Shown`: the page, its rows,
the slots, what it asks and says), and `draw` lays that out with the theme (`src/theme.rs`); the
theme has two more places for it (the slot grid's columns and the menu's width).

- The canvas now composes alpha (`draw.rs`), so that the menu can be drawn over pixels that are
  seen through. The home screen's pixels are opaque, and are drawn as before.
- Saving from the menu does not close it: the slot's picture is read from the game's picture
  alone, so the menu is not in it, and the new picture is seen at once.
- **What was tested** on a hidden screen, with the keyboard: opening and closing, every page,
  saving in two slots and loading one, a setting changed, the controls, the question before
  Quit, and Quit back to the games. **Not tested:** a gamepad (the hidden screen reads none), the
  mouse and touch in the menu, Android (built for it, not run on a phone), and remapping a control,
  which the menu does not do yet (it shows the controls and puts back the defaults).

**A test of the front end on the desktop writes in the cores' data folders,** as each core keeps
its data where its standalone app does (`~/.local/share/nesemu` and so on), whatever `--data-dir`
the front end has. So forge's `tools/drive.py` gives the app a data home of its own now
(`XDG_DATA_HOME` in `OUT/xdg`), as it keeps the person's gamepads and speakers out of a test:

```sh
../forge/tools/drive.py OUT wait:4 Return wait:5 focus F1 shot:menu -- \
    target/release/emuforge --data-dir /tmp/fe-test --folder "nes=FOLDER"
```

## The C API, for cores that are loaded

`PLAN.md` has cores that are loaded from each emulator's one binary through the C API. It is in
forge now (`ea0b661`): `emuforge.h`, `forge_c::export!(CORE)`, and forge-app's `library`, a game
that its caller steps, with the same calls as JSON. The test core (`forge-testcore`) has it in its
library, and its pictures say which frame they are and what was held, so a front end can check that
it shows each frame once with its input. **Not there yet:** an emulator's published binary that
exports it (it comes with the one binary), and a core that runs by itself, which is refused.

## Open

- Remapping a control in the front end's menu (the calls have the controls to show, and
  `default_controls`, but no call to change one).
- The menu with a gamepad, the mouse and touch, and on Android.
- Memory regions in the cores (`Console::memory`): none has them yet, but the test core.
- `--control` and `--core` reach an emulator's own program when its forge pin moves past
  `1090f67`: nesemu's has (`cab453a`); the other four not yet.

# Notes: what providers know (step 2 of `PLAN.md`)

What building it found (2026-12-03). forge's part is in its commits `186e532` (the network on
Android) and `016ad4d` (what the hub's API says of pictures and dates), and the hub's in `274ad52`.

## How it is made

`src/meta/` has it, and `src/cards.rs` draws it with the theme.

- **One record format** (`record.rs`): what one provider says of one game, with how it was
  matched (the player, a hash, another version, an id that both sides have, or the name), how
  sure the provider is (regvault's own `confidence`), its credit and terms, and whether the
  game's pictures may be shown. `join` makes what is shown: the player's own changes first, then
  for each field the surest record that has it. No record's pictures are shown when any record
  says no.
- **Providers** implement one trait (`Provider`), and one thread (`worker.rs`) asks them in order,
  each with what those before it said: emuforge's lists (built in), Hasheous, the hub, regvault.
  A provider says how it matched the version that it found; the game's other versions are
  matched through it ("by another version").
- **The table of matches** is in the library's file (`meta_matches`): for each game (its system
  and our id) and provider, the provider's key and how the match was made. Records are kept by
  provider and key (`meta_records`), so versions share one. That a provider knows nothing of a
  game is kept too, and asked again after 30 days. **The player's own changes** (`meta_player`)
  always win. No screen writes them yet: `Store::set_player` is the call for it.
- **A provider's group joins versions** whose names differ by region: regvault's `game_group`,
  from a match by a hash or by another version (a name can be wrong), is a key of
  `groups::group_by`. regvault's variants of "Super Mario World 2: Yoshi's Island" have the
  Japanese "Super Mario: Yossy Island" in its group (seen in one request), so the two are one
  entry once both have been seen. A unit test joins them by that example; no such pair is in the
  test collection, so it was not seen with real files. The `variants` call itself is not made:
  each record has its group, and a game's versions share its record.

## Kind to the services

- **Only the games that are seen are asked for:** the home screen sends those it drew, and half a
  page more, once each while it runs. The worker reads what is kept first, and asks only the
  providers that have not answered.
- **A budget a day for each service** (`net.rs`), counted in the library's file
  (`meta_requests`) by service and UTC day, every request counted, pictures too: regvault 400 (its
  API allows 1,000 for each address on its metadata) and one a second (it allows 100 a minute);
  Hasheous 200 and one a second; the hub 1,000. A 429 or 5xx is waited out as long as
  `Retry-After` says, or a minute that doubles each time in a row, up to a day; a service that
  cannot be reached is waited for the same way. Nothing says so on the screen.
- **When one waits, the providers after it only read what is kept,** so regvault is never asked
  for a title's pictures before the hub said whether they may be shown.
- **Requests** have only `User-Agent: emuforge-frontend/<version>`, and send the hashes of a
  game's data or its name. Every request is in the log (`meta`), with its status.
- **Nothing of regvault's is in this repository or CI:** its tests have no network, and their
  JSON has words of their own.

## What the services were found to be (2026-12-03)

With the 15 games of the test collection (three of each system):

- **regvault keys cartridges by the MD5 of the whole file** as No-Intro has it: the NES's with
  its header, the 32X's under `sega32x`, the N64's `.z64`. One test game's MD5 (Super Mario World,
  USA) is not one of its keys; found by its name, it got the record of a PAL release, whose box
  says so. A name match takes the lead of the group that has that name, whatever its region: the
  Mega CD's Lunar got its Japanese box. regvault's variants do not say their regions, so a match
  by name cannot choose one yet.
- **Discs are found by name** (Mega CD and Xbox). One Xbox test game is not in regvault's Xbox
  list by its name, and shows the picture of our own run instead.
- **Hasheous** answered for the three N64 test games, which are not in n64emu's list yet, with
  each dump's DAT name, regions and year.
- **The hub's list** of an emulator's titles is 392 KB for the NES (68 KB compressed), with an
  ETag. **It did not say which titles' pictures may not be shown** (three Xbox titles are for
  adults), so a front end could show their box from another provider. forge `016ad4d` and the hub
  `274ad52` add `"pictures": false` to those titles, and the day of each title's newest run, which
  the details panel shows beside how far it gets.
- regvault's box fronts are PNG or WebP, from 256 by 360 to larger; the hub's pictures are one
  WebP of 256 by 240.

## Pictures

Each is fetched once, read by a decoder in Rust (png, zune-jpeg, image-webp) only up to 4,096 on
a side, made no larger than 400 on a side, and kept as a lossy WebP of quality 80 in the data
folder's `pictures`. The 15 test pictures take 500,732 bytes this way, and took 3,160,167 as PNG
(the first try): about 33 KB each, so 10,000 games that all have a picture would take about
330 MB. They are read on a thread of their own when they are drawn, and at most 48 are kept in
memory (about 20 MB).

## The setting

**`online` in `settings.txt`** (`Settings::online`, "Look up games online" on the settings
screen): `on` unless it is `off`. `Meta::open` takes it, and the settings screen's switch turns
lookups on or off at once (`Home::set_online`, then `Meta::set_online`). Off, nothing is sent, and
what was had is still shown; turned on, what waited is asked for at once.

## Android

ureq with rustls and ring, with the roots built in (webpki-roots), so that it needs nothing of the
system's. **The app needs the INTERNET permission:** forge `186e532` adds `ANDROID_INTERNET=1` to
its APK script, and CI sets it; `cores` pins a forge that has it (`4c92538`).

## What it costs

Measured on the desktop, against `b4ac550` (before it), both built with the same cores and forge
(`b135cbc`):

- **The program** is 38,685,784 bytes stripped, 3,134,176 more (8.8%): HTTP with TLS and its
  roots, JSON, and the JPEG and WebP decoders (PNG was in it already).
- **A still home screen** on a hidden X screen (Xvfb, llvmpipe), the 15 test games with their
  pictures kept, 10 seconds after 20 to settle, two rounds of each: under 0.01 s of CPU and under
  one context switch a second for both; 68 threads against 66 (the two of `src/meta`, which wait
  for work and do nothing else), and 145 to 146 MB resident against 143. Most of the threads and
  memory are llvmpipe's, so this does not say what a real GPU or a phone costs.
- **A second start** with the same data folder showed every picture and description within 4
  seconds, and sent no request.

## Tested

- Unit tests, with no network: the record format and how records are joined (the player wins, no
  pictures for a title that shows none, a box before our run), regvault's and Hasheous's answers
  and the hub's list made records, the store, budgets and the setting (nothing is sent while it is
  off), the worker with a provider of its own (an answer is asked for once and kept, a game's
  versions share it, a service that waits is asked again), pictures (PNG, JPEG, WebP, too large,
  made small), the facts as lines, and a provider's group joining two names.
- **On a hidden screen** (forge's `tools/drive.py`, a data folder in `/tmp`), with the 15 games of
  the test collection: once with `online = off` (no request, no match kept, the screen as before),
  once online (pictures; the labels; descriptions with their credit; years, developers, genres;
  the list and the tiles), and again with the same folder (no request). The pictures taken were
  looked at.
- **Requests in these runs:** regvault 34, the hub 5, Hasheous 3. Before them, by hand, to learn
  the services: regvault's API 5 and its site 4, Hasheous 1, emuforge.org 10.
- The Android library (`cargo ndk`, arm64) builds and links. Nothing was run on a phone.

## Open

- **Not run on a phone:** the Android library builds and links with all of it.
- **A match by name can be of another region** (a PAL box for a USA game, a Japanese box for a
  USA disc). regvault's variants do not say their regions, so choosing one needs another way.
- **The player's own changes** have no screen yet, nor a way to choose another match.
- **The docs' address is shown, and not opened.** Showing the docs in the app is step 3.
- Only English names and descriptions are shown; the other languages are kept.
- One picture for each game, on its card: screenshots, fan art, logos and wheels are in the
  records, and not fetched until a view uses them.
- Hasheous's metadata proxy (IGDB, ScreenScraper) needs a key for the app from its team.

# Notes: libretro, both ways

What building libretro support found (2026-12-03). forge's part is `forge-libretro` (commits
`04740cf` and `1c1c2a0`) with forge-app's `Opens::Loaded`, `--install-libretro` and the Linux
packages (`70a12f0`, `a5733fa`); nesemu's libretro crate is its `3b4d9d7`.

## Our cores as libretro cores

- **The adapter is forge's, over forge-app's `Console`:** an emulator's `apps/<name>-libretro`
  crate is one line, `forge_libretro::export!(CORE)`, and it builds a library with exactly
  libretro's 25 functions, linked to nothing but libc, libm and libgcc (nesemu's, checked with
  `nm -D` and `ldd`). `<name> --install-libretro DIR` copies it unchanged from beside the program
  as `<name>_libretro.so`, with a `.info` made from the `Emulator`.
- **Not one file yet:** the library is a second file beside the program, built by the same
  `cargo build`, and the Linux packages carry both. The one binary (a library with a program's
  entry point) is the step after this, with the C API's `export!` in the same file.
- The picture is the console's RGBA, turned into `XRGB8888` where it is and lent; "the same as
  before" is a duplicate. Sound in batches. The RetroPad is the standard pad by position, through
  forge-app's `Controls` with the core's default mapping, so it is what a gamepad is in the app.
  Settings are core options (version 1, and variables for an older front end); one that waits for a
  reset is used at `retro_reset`. Saves are kept as the app keeps them, in the front end's save
  folder under the emulator's name, so `SAVE_RAM` is empty and the front end writes no `.srm`; a
  state that is loaded copies the save first. States have eight bytes before them (`FGLR` and the
  length), as a front end's buffer can be longer than the state; a state without them is read too.
- **Not given yet:** memory (`SYSTEM_RAM`) for achievements and cheats, as libretro wants a pointer
  into live memory and the interface's memory is read by copying; the mouse, light gun and keyboard
  devices beyond a light gun on port 1; a console that runs by itself (xbemu), which libretro could
  only run through the front end's Vulkan device.

## libretro cores in the front end

- **forge's host** (`forge_libretro::host`) loads a `*_libretro` library, asks it once what it is
  and for its options, and makes it a forge-app `Core` (`Opens::Loaded`), so the front end plays it
  as it plays ours, in the same window, with the same menu. One libretro core runs in a process at
  a time, as libretro's callbacks carry no context: one that is turned on ends the one before.
- **`SYSTEMS` is a list that is made once** (`Systems`, which is a slice to every user, as the
  array was), with each system's `cores`: ours first, then libretro ones. `lib.rs` makes ours; the
  libretro module adds the rest before anything reads the list (`libretro::start` in `main`).
  `System::core` became `System::cores`, with `games::player_for` choosing the one for a game.
- The core's log is `printf`'s. Rust cannot take a variadic call, so on Linux for x86-64 and ARM64
  the host reads the first four whole-number or pointer arguments where a plain function finds
  them; a number with a point shows as `?`.

## Tested

- **forge's both-ways test:** a test console exported by the adapter and played by the host in one
  process gives the same pictures and sound as the console used directly, its RetroPad buttons
  reach it by position, its stick past the dead zone, a state goes back, a setting applies, its
  save is kept and found again, and a second session ends the first.
- **`forge-libretro-check`** (no window), 900 to 1,200 frames each: nesemu's library with Mega Man 2
  and Kirby's Adventure (states and two loads again give the same frames; Kirby's save was kept,
  with its copy before the state); installed third-party cores, loaded in place: QuickNES (Mega Man
  2) and Snes9x (Super Mario World) pass; Genesis Plus GX (Gunstar Heroes, one title unpacked in a
  scratch folder and removed after) gives the same pictures after a state, but not the same sound,
  which is that core's own state; Mupen64Plus-Next is refused with its reason, the GPU.
- **RetroArch 1.20.0** on a hidden screen, with a config and home of its own: nesemu installed by
  `--install-libretro` showed Mega Man 2, took start, and saved and loaded a state (15,576 bytes).
- **The front end** on a hidden screen (`tools/drive.py`) with a folder of cores: the chooser on X,
  Mega Man 2 played by nesemu's libretro build and by QuickNES with start reaching the game, and
  Kirby's Adventure by nesemu's libretro build, its save in the scratch data folder.
- Not run: the Linux packages' build and check (`release/build-linux.sh`, which needs the
  container), any platform but Linux x86-64, sound by ear, gamepads, and cores of other systems
  than these.

## Open

- **The settings screen** has no row for the folder of cores yet: it is `--libretro` or the line in
  `settings.txt`, used from the next start.
- **GPU cores:** the host would have to give a core forge-app's OpenGL context (`SET_HW_RENDER`,
  `get_current_framebuffer`, `get_proc_address`) or a Vulkan device, and show its framebuffer.
- A core that opens files itself gets no game out of a ZIP: unpacking one to disk for it is not
  done.
- `--version` lists only the cores linked in, as it is answered before the folder of cores is read.
- snesemu, mdemu and n64emu have no libretro crate yet: each is the same two files and a forge pin.
