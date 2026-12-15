#!/usr/bin/env bash
# Fetches Linux x86_64 glibc forge-c cores needed by tools/capture-showcase.py
# from official emuforge GitHub Releases into OUT_DIR/lib<id>.so.
set -euo pipefail

out=${1:?usage: fetch-showcase-cores.sh OUT_DIR}
mkdir -p "$out"

cores=(nesemu snesemu mdemu gbemu gbaemu msemu n64emu wsemu)
for eid in "${cores[@]}"; do
  url=$(gh api "repos/emuforge/${eid}/releases?per_page=3" --jq '
    [.[] | .assets[] | select(
      (.name | contains("x86_64-linux"))
      and ((.name | contains("-core")) or (.name | contains("-libretro")))
      and (.name | contains("musl") | not)
      and (.name | endswith(".zip"))
    ) | .browser_download_url][0] // empty
  ')
  if [[ -z $url ]]; then
    echo "warning: no Linux x86_64 core asset found for $eid" >&2
    continue
  fi
  tmp=$(mktemp -d)
  curl -fsSL --proto '=https' --retry 3 -o "$tmp/core.zip" "$url"
  so=$(unzip -Z1 "$tmp/core.zip" | grep '\.so$' | head -n1)
  if [[ -n $so ]]; then
    unzip -p "$tmp/core.zip" "$so" > "$out/lib${eid}.so"
    echo "$eid -> $out/lib${eid}.so"
  fi
  rm -rf "$tmp"
done
