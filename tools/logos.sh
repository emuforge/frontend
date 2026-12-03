#!/bin/bash
# Draws the front end's logos to PNG files, when one changes. The app reads the PNG files only:
#
#   tools/logos.sh
#
# - packaging/linux/emuforge.png: the app's icon (256 pixels), from assets/logo/emuforge-icon.svg,
#   which is emuforge's, as the site has it;
# - assets/logo/emuforge-text.png: emuforge's name, for the top of the home screen.
#
# The emulators' icons are their own (each one's packaging/linux/<emulator>.png), and the app
# takes them from the emulators (their DESKTOP).
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
draw() { cargo run --quiet --release --manifest-path "$here/tools/logos/Cargo.toml" -- "$@"; }
mkdir -p "$here/packaging/linux"
draw "$here/assets/logo/emuforge-icon.svg" "$here/packaging/linux/emuforge.png" 256
draw "$here/assets/logo/emuforge-text.svg" "$here/assets/logo/emuforge-text.png" 96
