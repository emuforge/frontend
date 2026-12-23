#!/usr/bin/env python3
"""Sync offline emulator title lists into frontend/assets/titles/.

Reads the authoritative (emulator_id -> folder) CATALOG from src/cores.rs so new
systems are picked up automatically, then copies or downloads each emulator's
apps/<id>-lab/games.tsv and cabemu's apps/cabemu-lab/not-listed.tsv.

Usage:
  # Local sibling checkouts (used by ./harness sync-titles):
  python3 tools/sync-titles.py --from-repos ..

  # Check whether checked-in assets/titles/ matches local sibling checkouts:
  python3 tools/sync-titles.py --from-repos .. --check

  # GitHub Actions CI build-time refresh (downloads latest main from each repo):
  python3 tools/sync-titles.py --from-github
"""

from __future__ import annotations

import argparse
import concurrent.futures
import os
import pathlib
import re
import sys
import time
import urllib.error
import urllib.request

ARCADE_HEADER = (
    "# Arcade parent sets whose pictures are never fetched or shown: cabemu's not-listed.tsv\n"
    "# (apps/cabemu-lab), names only. Their clones are covered, as a set's id is its parent's.\n"
)


def parse_catalog(cores_rs: pathlib.Path) -> list[tuple[str, str]]:
    text = cores_rs.read_text(encoding="utf-8")
    pairs: list[tuple[str, str]] = []
    for block in text.split("CatalogEntry {")[1:]:
        m_emu = re.search(r'emulator_id:\s*"([^"]+)"', block)
        m_dir = re.search(r'folder:\s*"([^"]+)"', block)
        if m_emu and m_dir:
            pairs.append((m_emu.group(1), m_dir.group(1)))
    if not pairs:
        sys.exit(f"error: could not parse CATALOG from {cores_rs}")
    return pairs


def format_arcade_not_listed(raw_bytes: bytes) -> bytes:
    names = sorted(
        {
            line.split("\t", 1)[0].strip()
            for line in raw_bytes.decode("utf-8").splitlines()
            if line.strip() and not line.lstrip().startswith("#")
        }
    )
    body = "\n".join(names) + ("\n" if names else "")
    return (ARCADE_HEADER + body).encode("utf-8")


def fetch_raw_github(org: str, repo: str, ref: str, path: str, retries: int = 3) -> bytes | None:
    """Downloads a raw file from GitHub. Returns None on 404; raises on repeated transient failure."""
    url = f"https://raw.githubusercontent.com/{org}/{repo}/{ref}/{path}"
    headers = {"User-Agent": "emuforge-sync-titles/1.0"}
    token = os.environ.get("GH_TOKEN") or os.environ.get("GITHUB_TOKEN")
    if token:
        headers["Authorization"] = f"Bearer {token}"
    last_err: Exception | None = None
    for attempt in range(retries):
        req = urllib.request.Request(url, headers=headers)
        try:
            with urllib.request.urlopen(req, timeout=20) as resp:
                return resp.read()
        except urllib.error.HTTPError as e:
            if e.code == 404:
                return None
            last_err = e
        except (urllib.error.URLError, TimeoutError, OSError) as e:
            last_err = e
        if attempt + 1 < retries:
            time.sleep(1.5 * (attempt + 1))
    assert last_err is not None
    raise last_err


def load_from_repos(
    repos_dir: pathlib.Path, pairs: list[tuple[str, str]]
) -> tuple[dict[str, tuple[bytes, str]], tuple[bytes, str] | None]:
    found: dict[str, tuple[bytes, str]] = {}
    for emu_id, folder in pairs:
        src = repos_dir / emu_id / "apps" / f"{emu_id}-lab" / "games.tsv"
        if src.is_file():
            found[folder] = (src.read_bytes(), str(src))
    not_listed_path = repos_dir / "cabemu" / "apps" / "cabemu-lab" / "not-listed.tsv"
    not_listed = (
        (format_arcade_not_listed(not_listed_path.read_bytes()), str(not_listed_path))
        if not_listed_path.is_file()
        else None
    )
    return found, not_listed


def load_from_github(
    org: str, ref: str, pairs: list[tuple[str, str]], strict: bool
) -> tuple[dict[str, tuple[bytes, str]], tuple[bytes, str] | None]:
    found: dict[str, tuple[bytes, str]] = {}
    warnings: list[str] = []

    def fetch_one(emu_id: str, folder: str) -> tuple[str, bytes | None, str | None]:
        rel = f"apps/{emu_id}-lab/games.tsv"
        try:
            data = fetch_raw_github(org, emu_id, ref, rel)
            return folder, data, None
        except Exception as e:
            return folder, None, f"{org}/{emu_id}/{rel}: {e}"

    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
        futures = [pool.submit(fetch_one, emu, folder) for emu, folder in pairs]
        nl_fut = pool.submit(
            fetch_raw_github, org, "cabemu", ref, "apps/cabemu-lab/not-listed.tsv"
        )
        for fut, (emu_id, _) in zip(futures, pairs):
            folder, data, err = fut.result()
            if err:
                warnings.append(err)
            elif data is not None:
                found[folder] = (data, f"github:{org}/{emu_id}@{ref}")

        not_listed = None
        try:
            nl_data = nl_fut.result()
            if nl_data is not None:
                not_listed = (
                    format_arcade_not_listed(nl_data),
                    f"github:{org}/cabemu@{ref}",
                )
        except Exception as e:
            warnings.append(f"{org}/cabemu/apps/cabemu-lab/not-listed.tsv: {e}")

    for w in warnings:
        print(f"warning: failed to fetch {w} (keeping checked-in copy)", file=sys.stderr)
    if strict and warnings:
        sys.exit(f"error: {len(warnings)} title download(s) failed in --strict mode")
    return found, not_listed


def main() -> None:
    parser = argparse.ArgumentParser(description="Sync emulator games.tsv lists into frontend.")
    src = parser.add_mutually_exclusive_group(required=True)
    src.add_argument("--from-repos", type=pathlib.Path, help="Directory holding sibling emulator repos")
    src.add_argument("--from-github", action="store_true", help="Fetch latest games.tsv from GitHub")
    parser.add_argument("--org", default="emuforge", help="GitHub org (default: emuforge)")
    parser.add_argument("--ref", default="main", help="Git ref/branch on GitHub (default: main)")
    parser.add_argument("--check", action="store_true", help="Exit non-zero if any file is out of date")
    parser.add_argument("--strict", action="store_true", help="Fail if any GitHub fetch errors")
    args = parser.parse_args()

    frontend = pathlib.Path(__file__).resolve().parent.parent
    cores_rs = frontend / "src" / "cores.rs"
    titles_rs_text = (frontend / "src" / "titles.rs").read_text(encoding="utf-8")
    titles_dir = frontend / "assets" / "titles"
    titles_dir.mkdir(parents=True, exist_ok=True)

    pairs = parse_catalog(cores_rs)
    if args.from_repos is not None:
        found, not_listed = load_from_repos(args.from_repos.resolve(), pairs)
    else:
        found, not_listed = load_from_github(args.org, args.ref, pairs, args.strict)

    stale: list[str] = []
    updated: list[str] = []

    for _emu_id, folder in pairs:
        if folder not in found:
            continue
        src_bytes, origin = found[folder]
        dst = titles_dir / f"{folder}.tsv"
        dst_bytes = dst.read_bytes() if dst.is_file() else None
        if src_bytes != dst_bytes:
            if args.check:
                status = "missing" if dst_bytes is None else "out of date"
                stale.append(f"  assets/titles/{folder}.tsv ({status} vs {origin})")
            else:
                dst.write_bytes(src_bytes)
                updated.append(f"  assets/titles/{folder}.tsv <- {origin}")
        expected_include = f"assets/titles/{folder}.tsv"
        if expected_include not in titles_rs_text:
            stale.append(f"  src/titles.rs does not include {expected_include}")

    if not_listed is not None:
        want, origin = not_listed
        dst = titles_dir / "arcade-no-pictures.txt"
        have = dst.read_bytes() if dst.is_file() else None
        if want != have:
            if args.check:
                stale.append(f"  assets/titles/arcade-no-pictures.txt (out of date vs {origin})")
            else:
                dst.write_bytes(want)
                updated.append(f"  assets/titles/arcade-no-pictures.txt <- {origin}")

    checked = len(found)
    if args.check:
        if stale:
            print("frontend title lists are out of sync:")
            print("\n".join(stale))
            print("Run: ./harness sync-titles")
            sys.exit(1)
        print(f"All {checked} emulator title lists in assets/titles/ are up to date.")
        return

    if updated:
        print(f"Synced {len(updated)} title file(s) across {checked} emulator(s):")
        print("\n".join(updated))
    else:
        print(f"All {checked} emulator title lists are already up to date.")

    unwired = [s for s in stale if "src/titles.rs" in s]
    if unwired:
        print("Warning: add these to src/titles.rs LISTS:")
        print("\n".join(unwired))
        sys.exit(1)


if __name__ == "__main__":
    main()
