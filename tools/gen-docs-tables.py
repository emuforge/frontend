#!/usr/bin/env python3
"""Generates synchronized Markdown tables for frontend docs from src/cores.rs.

Usage:
    python3 tools/gen-docs-tables.py           # update docs/systems.md and README.md in place
    python3 tools/gen-docs-tables.py --check   # exit non-zero if generated blocks are stale
    python3 tools/gen-docs-tables.py --emulators   # the ids of the emulators that are in the app
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CORES_RS = ROOT / "src" / "cores.rs"

ENTRY_RE = re.compile(
    r'CatalogEntry\s*\{\s*'
    r'folder:\s*"([^"]+)",\s*'
    r'label:\s*"([^"]+)",\s*'
    r'name:\s*"([^"]+)",\s*'
    r'emulator_id:\s*"([^"]+)",\s*'
    r'extensions:\s*&\[([^\]]+)\],\s*'
    r'own_screen:\s*(true|false),?\s*\}',
    re.S,
)

BEGIN_MARKER = "<!-- BEGIN:SYSTEMS_TABLE -->"
END_MARKER = "<!-- END:SYSTEMS_TABLE -->"


def parse_catalog():
    src = CORES_RS.read_text(encoding="utf-8")
    start = src.index("pub const CATALOG:")
    entries = []
    for m in ENTRY_RE.finditer(src, start):
        folder, label, name, emu_id, exts_raw, own_screen = m.groups()
        exts = re.findall(r'"([^"]+)"', exts_raw)
        entries.append(
            {
                "folder": folder,
                "label": label,
                "name": name,
                "emulator_id": emu_id,
                "extensions": exts,
                "own_screen": own_screen == "true",
            }
        )
    if not entries:
        raise SystemExit(f"Failed to parse CATALOG from {CORES_RS}")
    return entries


def render_table(entries, link_site=True):
    lines = [
        "| System | Folder | Core | Form factor | Supported extensions |",
        "|---|---|---|---|---|",
    ]
    for e in entries:
        emu = e["emulator_id"]
        if link_site:
            core_cell = f"[{emu}](https://emuforge.org/emulators/{emu}/)"
        else:
            core_cell = f"[{emu}](https://github.com/emuforge/{emu})"
        form = "Handheld" if e["own_screen"] else "Console"
        exts = ", ".join(f"`.{x}`" for x in e["extensions"])
        lines.append(f"| {e['name']} | `{e['folder']}` | {core_cell} | {form} | {exts} |")
    return "\n".join(lines)


def folder_table():
    """The names that a system's folder can have, from src/folder_names.rs."""
    src = (ROOT / "src" / "folder_names.rs").read_text(encoding="utf-8")
    src = src[src.index("pub const FOLDER_NAMES"):src.index("/// Who made it")]
    rows = re.findall(r'\(\s*"(\w+)",\s*&\[(.*?)\],?\s*\)', src, re.S)
    if len(rows) < 20:
        raise SystemExit("Failed to parse FOLDER_NAMES from src/folder_names.rs")
    lines = ["| Folder | Also found as |", "|---|---|"]
    for system, names in rows:
        others = [n for n in re.findall(r'"(\w+)"', names) if n != system]
        lines.append(f"| `{system}` | {', '.join(f'`{n}`' for n in others) or '-'} |")
    return "\n".join(lines)


def sync_file(path: Path, table: str, check: bool, begin=BEGIN_MARKER, end=END_MARKER) -> bool:
    text = path.read_text(encoding="utf-8")
    pattern = re.compile(re.escape(begin) + r".*?" + re.escape(end), re.S)
    replacement = f"{begin}\n{table}\n{end}"
    if not pattern.search(text):
        raise SystemExit(f"{path}: missing {begin} / {end} markers")
    updated = pattern.sub(replacement, text, count=1)
    if updated == text:
        return True
    if check:
        print(f"OUT OF DATE: {path} (run python3 tools/gen-docs-tables.py)", file=sys.stderr)
        return False
    path.write_text(updated, encoding="utf-8")
    print(f"Updated {path.relative_to(ROOT)}")
    return True


def main():
    check = "--check" in sys.argv[1:]
    entries = parse_catalog()
    if "--emulators" in sys.argv[1:]:
        print(" ".join(e["emulator_id"] for e in entries))
        return
    ok = True
    docs_systems = ROOT / "docs" / "systems.md"
    if docs_systems.exists():
        ok &= sync_file(docs_systems, render_table(entries, link_site=True), check)
        begin, end = "<!-- BEGIN:FOLDERS_TABLE -->", "<!-- END:FOLDERS_TABLE -->"
        ok &= sync_file(docs_systems, folder_table(), check, begin, end)
    readme = ROOT / "README.md"
    if readme.exists():
        ok &= sync_file(readme, render_table(entries, link_site=False), check)
    if not ok:
        raise SystemExit(1)
    print(f"Synced {len(entries)} catalog systems from src/cores.rs.")


if __name__ == "__main__":
    main()
