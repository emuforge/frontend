# Controls and touch overlay

emuforge supports four input methods simultaneously across every menu and game: **gamepad**,
**keyboard**, **mouse**, and **touchscreen**.

## Gamepad handling and hot-plugging

- Gamepads work out of the box using standard positional bindings (South = confirm/play, East =
  back, West = versions/context, North = search, `L1`/`R1` = systems, `L2`/`R2` = the next letter,
  `Select` = cycle view, `Start` = settings, Home/Guide = in-game pause menu), including full
  4-way gamepad navigation across every Settings category (including **Settings -> Server**) with
  context-sensitive button hints.
- Open **Settings -> Controllers -> Navigation** to customize general frontend navigation behavior
  (**Swap Confirm / Back (A / B)**, **L2 / R2 Jump by Letter**, **Wrap System Tab Navigation**)
  and rebind, unbind, or reset individual frontend navigation buttons. All changes apply live and
  persist in `settings.txt`.
- Up to four controller ports can be configured independently in **Settings -> Controllers** with
  per-port device selection, analog deadzones, rumble strength, and named controller profiles.
- When no gamepads are connected, hot-plug polling sleeps at a low 2 Hz cadence so the app stays
  idle without spinning CPU threads.
- In a game streamed from an emuserver, `F3` (or Select and Down on a gamepad) cycles the stream's
  stats overlay: off, compact (frame rate and latency), and detailed (with the frame-time graph).

## Visual controller remapping

Each loaded `forge-c` core serves its own console controller SVG diagram and logical button layout
to the frontend:

- Open **Settings -> Controllers** (or **Controls** inside the in-game pause menu) to inspect live
  controller diagrams and rebind individual buttons, D-pads, analog sticks, and triggers.
- A **Guided Wizard** walks through every control for the active console in order and saves
  bindings cleanly to the core's `controls.txt`.
- Analog capture requires deliberate deflection and center-return settle, rejecting accidental stick
  drift or brief grazes.
- Per-game overrides layer cleanly over named profiles and core defaults without duplicating
  settings.

## Touch overlay for mobile and touch PCs

On Android, iOS, and desktop Mobile Mode, emuforge renders an interactive touch controller overlay:

- Automatic portrait and landscape layouts adapt to console aspect ratios (including vertical
  placement for dual-screen handhelds such as Nintendo DS so the game stays clear of thumbs).
- Multi-touch D-pad diagonals and simultaneous button presses work natively.
- A PlayStation has two controllers here, the Digital Pad and the DualShock, each with its own
  layout. **Auto** shows the one that the game reads, and goes over to the DualShock when the game
  turns the sticks on. **Controller** on the Touch page chooses one by hand, for one game or for all.
- An arcade game has the buttons that its panel had, from none to six, and a joystick that comes to
  wherever your left thumb goes down. A vertical game has its controls in the strip below its picture.
  The Touch page changes the number of buttons, or puts a D-pad in place of the joystick.
- A racing game has an analog stick, pedals (slide down on one for less), its gears, and its own buttons
  by their names. A light-gun game has a stick that points at the screen, and **a tap on the picture is
  a shot there**, as a click of the mouse is. A game with two joysticks has two.
- A finger on the picture is the mouse or the stylus for every game that has one.
- Fullscreen 1:1 touch layout editing inside the pause menu lets you drag, resize, and reposition
  controls directly over the paused game and persists changes per system and orientation.
