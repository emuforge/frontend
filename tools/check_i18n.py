#!/usr/bin/env python3
"""Validate emuforge frontend i18n catalogs, core-setting coverage, and interactive UI strings.

Usage:
  python3 tools/check_i18n.py            # Run catalog + core_settings checks (exits non-zero on error)
  python3 tools/check_i18n.py --scan-ui  # Also report candidate hardcoded interactive strings in src/
"""
import argparse
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
I18N_DIR = ROOT / "assets" / "i18n"
CORE_SETTINGS_RS = ROOT / "src" / "core_settings.rs"
LOCALES = [
    "en", "es", "pt", "fr", "de", "it", "nl", "pl",
    "ru", "tr", "vi", "da", "ja", "zh-CN", "zh-TW", "ko",
]
PLACEHOLDER_RE = re.compile(r"\{([A-Za-z0-9_]+)\}")


def flatten(obj: dict, prefix: str = "") -> dict[str, str]:
    out: dict[str, str] = {}
    for k, v in obj.items():
        nk = f"{prefix}.{k}" if prefix else k
        if isinstance(v, dict):
            out.update(flatten(v, nk))
        elif isinstance(v, str):
            out[nk] = v
    return out


def check_catalogs() -> tuple[dict[str, str], list[str]]:
    errors: list[str] = []
    tables: dict[str, dict[str, str]] = {}
    for loc in LOCALES:
        p = I18N_DIR / f"{loc}.json"
        if not p.exists():
            errors.append(f"Missing locale file: {p}")
            continue
        try:
            tables[loc] = flatten(json.loads(p.read_text(encoding="utf-8")))
        except Exception as exc:
            errors.append(f"Invalid JSON in {p}: {exc}")

    if "en" not in tables:
        return {}, errors

    en = tables["en"]
    en_keys = set(en.keys())
    for loc, tbl in tables.items():
        keys = set(tbl.keys())
        missing = sorted(en_keys - keys)
        extra = sorted(keys - en_keys)
        if missing:
            errors.append(f"[{loc}] Missing {len(missing)} keys from en.json: {missing[:10]}")
        if extra:
            errors.append(f"[{loc}] Extra {len(extra)} keys not in en.json: {extra[:10]}")
        for k, val in tbl.items():
            if k in en and en[k].strip() and not val.strip():
                errors.append(f"[{loc}] Empty value for key '{k}'")
            if "\u2014" in val:
                errors.append(f"[{loc}] Em dash (U+2014) not allowed in '{k}': {val!r}")
            if loc != "en" and k in en:
                exp = set(PLACEHOLDER_RE.findall(en[k]))
                got = set(PLACEHOLDER_RE.findall(val))
                if got != exp:
                    errors.append(
                        f"[{loc}] Placeholder mismatch for '{k}': expected {sorted(exp)}, got {sorted(got)}"
                    )
    return en, errors


def check_core_settings(en: dict[str, str]) -> list[str]:
    errors: list[str] = []
    if not CORE_SETTINGS_RS.exists():
        return [f"Missing {CORE_SETTINGS_RS}"]
    src = CORE_SETTINGS_RS.read_text(encoding="utf-8")
    m = re.search(r"#\[cfg\(test\)\]", src)
    if m:
        src = src[: m.start()]

    # Every APP_SETTINGS and STREAM_SETTINGS ID must have core_setting.label.<id>
    for sid in re.findall(r'\("([a-z0-9_-]+)",\s*"[^"]+",\s*Values::', src):
        key = f"core_setting.label.{sid}"
        if key not in en:
            errors.append(f"core_settings.rs setting '{sid}' is missing '{key}' in en.json")

    # Every core_setting.desc.<id> and core_setting.value.<id> referenced in core_settings.rs must exist
    for key in sorted(set(re.findall(r'"(core_setting\.[a-z0-9_.-]+)"', src))):
        if key not in en:
            errors.append(f"core_settings.rs references missing i18n key '{key}'")

    # Every static i18n::t("...") and i18n::tf("...", ...) key in src/**/*.rs must exist in en.json
    for rs in sorted((ROOT / "src").rglob("*.rs")):
        text = rs.read_text(encoding="utf-8")
        tm = re.search(r"#\[cfg\(test\)\]", text)
        if tm:
            text = text[: tm.start()]
        for key in re.findall(r'i18n::t(?:f)?\(\s*"([a-z0-9_.-]+)"', text):
            if key not in en:
                rel = rs.relative_to(ROOT)
                errors.append(f"{rel} references missing i18n key '{key}'")

    return errors


def scan_interactive_ui() -> list[str]:
    """Advisory scan for hardcoded English literals inside interactive UI builder patterns."""
    findings: list[str] = []
    ui_files = [
        "src/meta_ui.rs",
        "src/home.rs",
        "src/game_menu.rs",
        "src/live_rooms.rs",
        "src/room_ui.rs",
        "src/setup_view.rs",
        "src/core_settings_view.rs",
        "src/controllers_view.rs",
        "src/shells/mod.rs",
        "src/shells/deck.rs",
        "src/shells/folio.rs",
        "src/shells/kart.rs",
        "src/shells/forge01.rs",
    ]
    interactive_markers = ("Row::new(", "draw_button(", "ContextAction::", "InfoBtn::", "MenuHit::", "Hit::")
    ignore_tokens = {
        "emuforge", "emuforge.org", "REG-Vault", "REG-VAULT", "IGDB", "SteamGridDB",
        "GitHub", "Selkies", "FOLIO", "KART", "DECK", "FORGE-01", "EMUFORGE",
        "OK", "ESC", "OSK", "A", "B", "X", "Y", "LB", "RB", "LT", "RT", "Tab",
        "Start", "Select", "Sel", "LB/RB", "Y / CTRL+K", "PLAYS", "LAST RUN",
        "REGION", "SET", "CRT", "LCD", "RGB", "VGA", "NTSC", "PAL", "HDMI",
    }
    for rel in ui_files:
        p = ROOT / rel
        if not p.exists():
            continue
        src = p.read_text(encoding="utf-8")
        m = re.search(r"#\[cfg\(test\)\]", src)
        if m:
            src = src[: m.start()]
        for lineno, line in enumerate(src.splitlines(), 1):
            stripped = line.strip()
            if stripped.startswith("//") or "i18n::" in stripped:
                continue
            if not any(tok in stripped for tok in interactive_markers):
                continue
            for lit in re.findall(r'"([A-Za-z][^"{}]{1,60})"', stripped):
                if lit in ignore_tokens:
                    continue
                if any(x in lit for x in (".", "/", "::", "_", "http")):
                    continue
                findings.append(f"{rel}:{lineno}: {lit!r}")
    return findings


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--scan-ui",
        action="store_true",
        help="Print candidate hardcoded English strings in interactive UI builders",
    )
    args = parser.parse_args()

    en, errors = check_catalogs()
    errors.extend(check_core_settings(en))

    if errors:
        print(f"i18n check FAILED ({len(errors)} issue(s)):", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1

    print(
        f"i18n check OK: {len(LOCALES)} locales x {len(en)} keys, "
        "100% key/placeholder parity, 0 em dashes, core_settings keys verified."
    )

    if args.scan_ui:
        hits = scan_interactive_ui()
        print(f"Interactive UI literal scan: {len(hits)} candidate(s)")
        for h in hits:
            print(f"  {h}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
