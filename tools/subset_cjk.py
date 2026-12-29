#!/usr/bin/env python3
"""Generate a compact CJK + Hangul fallback font subset for emuforge/frontend.

Scans all CJK/Korean UI translation catalogs (`assets/i18n/{ja,zh-CN,zh-TW,ko}.json`)
plus language autonyms and subsets Noto Sans CJK Regular (SIL OFL 1.1) into
`assets/fonts/NotoSansCJK-Subset.otf` using `pyftsubset` (from `fonttools`).

Usage:
    python3 tools/subset_cjk.py [--source /path/to/NotoSansCJK-Regular.ttc]

Re-run whenever new Japanese, Chinese, or Korean characters are added to the
translation catalogs. `cargo test` verifies 100% glyph coverage against this subset.
"""

from __future__ import annotations

import argparse
import json
import pathlib
import shutil
import subprocess
import sys

CJK_LOCALES = ("ja", "zh-CN", "zh-TW", "ko")
EXTRA_CHARS = "日本語简体中文繁體中文한국어…·•—–「」『』【】（）！？、。：；，．"
DEFAULT_SOURCES = (
    pathlib.Path("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"),
    pathlib.Path("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc"),
    pathlib.Path("/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc"),
)


def collect_strings(node: object, out: list[str]) -> None:
    if isinstance(node, dict):
        for v in node.values():
            collect_strings(v, out)
    elif isinstance(node, str):
        out.append(node)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=pathlib.Path, help="Path to NotoSansCJK-Regular.ttc or .otf")
    parser.add_argument("--font-number", type=int, default=0, help="Font index inside .ttc (default: 0 = JP/Pan-CJK)")
    args = parser.parse_args()

    pyftsubset = shutil.which("pyftsubset")
    if not pyftsubset:
        print("error: pyftsubset not found. Install fonttools (e.g. `sudo apt install fonttools` or `pip install fonttools`).", file=sys.stderr)
        return 1

    repo = pathlib.Path(__file__).resolve().parent.parent
    i18n_dir = repo / "assets" / "i18n"
    out_font = repo / "assets" / "fonts" / "NotoSansCJK-Subset.otf"

    source = args.source
    if source is None:
        source = next((p for p in DEFAULT_SOURCES if p.exists()), None)
    if source is None or not source.exists():
        print("error: NotoSansCJK-Regular.ttc not found. Pass --source /path/to/NotoSansCJK-Regular.ttc", file=sys.stderr)
        return 1

    chars: set[str] = set(EXTRA_CHARS)
    for loc in CJK_LOCALES:
        path = i18n_dir / f"{loc}.json"
        if not path.exists():
            print(f"error: missing locale catalog {path}", file=sys.stderr)
            return 1
        data = json.loads(path.read_text(encoding="utf-8"))
        strings: list[str] = []
        collect_strings(data, strings)
        for s in strings:
            for ch in s:
                if ord(ch) > 0x024F:  # non-Basic/Extended-Latin glyphs
                    chars.add(ch)

    unicodes = ",".join(f"U+{ord(c):04X}" for c in sorted(chars))
    cmd = [
        pyftsubset,
        str(source),
        f"--output-file={out_font}",
        f"--unicodes={unicodes}",
        "--layout-features=",
        "--no-hinting",
        "--desubroutinize",
        "--drop-tables+=DSIG,GPOS,GSUB,GDEF,vhea,vmtx,VORG",
    ]
    if source.suffix.lower() == ".ttc":
        cmd.append(f"--font-number={args.font_number}")

    subprocess.run(cmd, check=True)
    size_kb = out_font.stat().st_size / 1024.0
    print(f"Wrote {out_font} ({len(chars)} unique glyphs, {size_kb:.1f} KiB)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
