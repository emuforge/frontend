#!/usr/bin/env bash
# Downloads pre-built arm64-v8a forge-c core shared libraries listed in the emuforge hub manifest
# into an output directory suitable for `ANDROID_EXTRA_LIBS_DIR` (bundled in the APK's
# `lib/arm64-v8a/` without compiling emulator cores from source inside the frontend repo).
#
# Usage: fetch-android-cores.sh OUT_DIR [MANIFEST_URL]
set -euo pipefail

OUT_DIR="${1:?usage: fetch-android-cores.sh OUT_DIR [MANIFEST_URL]}"
MANIFEST_URL="${2:-https://emuforge.org/hub/api/v1/manifest.json}"

# Only the app's own systems (CATALOG in src/cores.rs): the hub lists emulators that are not in it
# yet, and a core that the app does not use only makes the package larger.
TOOLS=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
EMULATORS=$(python3 "$TOOLS/gen-docs-tables.py" --emulators)

mkdir -p "$OUT_DIR"

TMP_DIR=$(mktemp -d)
trap 'rm -rf "$TMP_DIR"' EXIT

MANIFEST="$TMP_DIR/manifest.json"
echo "Fetching hub manifest from $MANIFEST_URL ..."
if ! curl -fsSL --retry 3 --retry-delay 2 "$MANIFEST_URL" -o "$MANIFEST"; then
  echo "Warning: could not fetch $MANIFEST_URL; bundling zero pre-built Android cores." >&2
  exit 0
fi

python3 - "$MANIFEST" "$OUT_DIR" "$TMP_DIR" "$EMULATORS" <<'PY'
import hashlib
import json
import os
import shutil
import sys
import urllib.request
import zipfile

manifest_path, out_dir, tmp_dir = sys.argv[1:4]
in_app = set(sys.argv[4].split())
with open(manifest_path, "r", encoding="utf-8") as fh:
    data = json.load(fh)

count = 0
for emu in data.get("emulators", []):
    emu_id = emu.get("id", "").strip()
    if emu_id not in in_app:
        print(f"Leaving out {emu_id}: it is not in the app")
        continue
    channels = emu.get("channels", {})
    chosen = None
    for ch in ("stable", "nightly"):
        rel = channels.get(ch)
        if not rel:
            continue
        for asset in rel.get("assets", []):
            if (
                asset.get("platform") == "android-arm64"
                and asset.get("kind") == "core"
                and "emuforge-c" in asset.get("capabilities", [])
            ):
                chosen = (ch, rel.get("tag", ""), asset)
                break
        if chosen:
            break
    if not chosen:
        continue
    ch, tag, asset = chosen
    url = asset["url"]
    expected_sha = asset.get("sha256")
    archive = os.path.join(tmp_dir, f"{emu_id}.zip")
    print(f"Downloading {emu_id} ({ch} {tag}) from {url} ...")
    try:
        urllib.request.urlretrieve(url, archive)
    except Exception as exc:
        print(f"Warning: failed to download {emu_id}: {exc}", file=sys.stderr)
        continue
    if expected_sha:
        h = hashlib.sha256()
        with open(archive, "rb") as fh:
            for chunk in iter(lambda: fh.read(65536), b""):
                h.update(chunk)
        got = h.hexdigest()
        if got.lower() != expected_sha.lower():
            print(
                f"Error: SHA-256 mismatch for {emu_id}: expected {expected_sha}, got {got}",
                file=sys.stderr,
            )
            sys.exit(1)
    if zipfile.is_zipfile(archive):
        with zipfile.ZipFile(archive) as zf:
            so_members = [m for m in zf.namelist() if m.endswith(".so")]
            if not so_members:
                print(f"Warning: no .so found inside {emu_id} archive", file=sys.stderr)
                continue
            target = os.path.join(out_dir, f"lib{emu_id}_core.so")
            with zf.open(so_members[0]) as src, open(target, "wb") as dst:
                shutil.copyfileobj(src, dst)
            count += 1
    elif archive.endswith(".so"):
        target = os.path.join(out_dir, f"lib{emu_id}_core.so")
        shutil.copyfile(archive, target)
        count += 1

print(f"Prepared {count} pre-built arm64-v8a core(s) in {out_dir}")
PY
