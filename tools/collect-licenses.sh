#!/bin/bash
# Puts each core's licence, its credits and the licences of what it was ported from into
# licenses/<core>/, and the font's into licenses/, for a package (forge's release/ copies
# licenses/ into it). Run it with the cores checked out beside this repository, at their pins
# (tools/checkout.sh):
#
#   tools/collect-licenses.sh
#
# licenses/ is made each time, and is not kept in the repository.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
parent=$(dirname "$here")
rm -rf "$here/licenses"
mkdir -p "$here/licenses"
cp "$here/assets/fonts/OFL.txt" "$here/licenses/NotoSans-OFL.txt"
while read -r name _; do
  case "$name" in '' | '#'*) continue ;; esac
  to=$here/licenses/$name
  mkdir -p "$to"
  cp "$parent/$name/COPYING" "$to/COPYING"
  [ ! -f "$parent/$name/ATTRIBUTION.md" ] || cp "$parent/$name/ATTRIBUTION.md" "$to/"
  [ ! -d "$parent/$name/licenses" ] || cp -R "$parent/$name/licenses/." "$to/"
done < "$here/cores"
find "$here/licenses" -type f | sort | sed "s|$here/||"
