#!/bin/bash
# Renders all controller SVGs in assets/controller/ to crisp 800x520 PNGs (2x DPI of 400x260)
# using tools/logos (resvg). Run whenever a controller SVG changes:
#
#   tools/controllers.sh
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
draw() { cargo run --quiet --release --offline --manifest-path "$here/tools/logos/Cargo.toml" -- "$@"; }
for svg in "$here"/assets/controller/*-controller.svg; do
    png="${svg%.svg}.png"
    draw "$svg" "$png" 520
    echo "rendered $(basename "$png")"
done
