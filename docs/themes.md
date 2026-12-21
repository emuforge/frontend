# Themes and layouts

emuforge ships with four distinct, live-switchable interface themes under **Settings ->
Appearance**. Every theme shares the same underlying library cache, navigation shortcuts, and
in-game pause capabilities while offering a tailored visual language and layout set.

Browse live Dark and Light screenshots of all four themes on the
[Themes showcase](https://emuforge.org/frontend/themes/).

## The four built-in themes

### DECK

A 10-foot handheld and couch interface designed for rapid browsing with a gamepad.

- **Views:** **Carousel** (focused cover strip over ambient artwork), **Hero Banner** (widescreen
  16:9 showcase), **Big Grid** (scaled cover tiles with focus zoom), and **Couch List** (split list
  and details pane with feathered hero art).
- **Pause menu:** floating top-left frosted HUD pill with cover art and emulator wordmark plus a
  right-hand Quick Access blade that leaves the paused game visible, with Resume and Quit pinned
  side by side at its top.

### KART

A tactile cartridge-rack and arcade cabinet shell inspired by classic hardware collections.

- **Views:** **Rack** (molded cartridge and optical-disc shells), **Marquee** (cabinet marquee
  header with quick launch), **Spines** (shelf spines paired with Hero art), and **Catalog** (PVM
  monitor bay and structured metadata sheet).
- **Pause menu:** right-hand Service Menu blade with racing stripe, gold-framed cover art, and
  emulator wordmark while keeping the paused gameplay canvas open on the left, with Resume and
  Quit pinned side by side under the header.

### FOLIO

An editorial archive layout emphasizing typography, clean rules, and museum-grade artwork framing.

- **Views:** **Wall** (gallery wall), **Spread** (magazine-style two-column detail spread),
  **Folio** (framed artwork plate with editorial synopsis), and **Index** (compact archival table),
  all anchored by a collapsible left Atelier Rail.
- **Pause menu:** translucent centered theater card framed over the dimmed paused game with serif
  headings, cover plate, and emulator wordmark, with Resume and Quit pinned side by side under the
  header.

### FORGE-01

A high-density neo-retro command deck with chamfered panels, telemetry readouts, and 5-LED
compatibility meters.

- **Views:** **Console** (primary telemetry deck with live compatibility breakdown, hardware tags,
  and rapid action triggers) plus compact list and grid modes.
- **Pause menu:** left-hand machined control rail with chamfered focus frames, inline save slots,
  and emulator wordmark. Resume is the rail's first entry and Quit to Library its last, so both
  are always on screen.

## Color modes, dynamic emulator palettes, and Hero backdrops

- **Dark, Light, and Auto OS:** every theme adapts cleanly across Dark and Light polarity with
  high-contrast text and icon legibility.
- **22 official emulator palettes:** enable **Dynamic Emulator Theme** to shift accent colors
  automatically to match the currently selected console (or lock onto any single emulator palette
  or custom HSV color wheel override).
- **Ambient Hero Backdrops:** washes the background and details headers with per-pixel edge
  feathered Hero artwork when available, using debounced crossfades on GPU so rapid scrolling stays
  smooth.

## Mobile Mode

A persisted **Mobile Mode** toggle in **Settings -> Appearance** (enabled automatically on Android
and iOS) adapts every theme for portrait and landscape touchscreens:

- Floating compact top pill bar with touch-friendly search and settings buttons
- Persistent bottom navigation bar (**Library**, **Favorites**, **Systems**, **Settings**)
- Slide-up **Systems Sheet** and **Game Detail Sheet** with safe-area notch and gesture-bar insets
- Dedicated mobile portrait and landscape pause menus
