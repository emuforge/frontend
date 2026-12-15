#!/usr/bin/env python3
"""Captures Dark and Light showcase screenshots of emuforge across every theme
and key feature screen using the headless `emuforge --cpu --agent` interface
and the open-source `emuforge/homebrew` showcase repository.

Zero private ROMs, zero scraping API keys, and zero third-party commercial art:
every ROM, cover, hero, and transparent logo comes directly from `--homebrew-dir`
(`emuforge/homebrew`), seeded cleanly into a disposable `/tmp` SQLite library.

Designed to run identically on a developer workstation or on GitHub Actions
runners whenever `emuforge/frontend` cuts a stable release (`--tarball`).
"""

from __future__ import annotations

import argparse
import getpass
import json
import os
import shutil
import sqlite3
import subprocess
import tarfile
import tempfile
import time
from pathlib import Path
from PIL import Image, ImageFilter

ROOT = Path(__file__).resolve().parent.parent

SYS_TO_CORE = {
    "nes": "nesemu",
    "snes": "snesemu",
    "md": "mdemu",
    "gb": "gbemu",
    "gba": "gbaemu",
    "sms": "msemu",
    "n64": "n64emu",
    "wonderswan": "wsemu",
}

# Extensible theme showcase specification. Add new themes here when introduced to the app.
THEMES = [
    {
        "id": "deck",
        "name": "DECK",
        "tagline": "10-foot handheld and couch shell",
        "description": (
            "Built for effortless gamepad browsing from the couch or a handheld PC, "
            "with large cover art, edge-feathered Hero backdrops, quick filter pills, "
            "and a floating in-game Quick Access blade."
        ),
        "accent": "#3b82f6",
        "views": [
            {
                "slug": "carousel",
                "layout": "showcase",
                "title": "Carousel",
                "caption": "Focused cover carousel over an edge-feathered Hero backdrop with instant Play and metadata actions.",
                "system_tab": "All",
                "step_right": 9,
            },
            {
                "slug": "hero",
                "layout": "hero",
                "title": "Hero Banner",
                "caption": "Widescreen 16:9 Hero banner strip designed for big-screen and handheld browsing.",
                "system_tab": "Mega Drive",
                "step_right": 0,
            },
            {
                "slug": "grid",
                "layout": "tiles",
                "title": "Big Grid",
                "caption": "High-density cover art wall with smooth focus padding and quick system tabs.",
                "system_tab": "All",
                "step_right": 2,
            },
            {
                "slug": "list",
                "layout": "list",
                "title": "Couch List",
                "caption": "Two-column couch list pairing fast title scanning with cover art, Hero wash, and compatibility status.",
                "system_tab": "GBA",
                "step_right": 0,
            },
        ],
        "pause": {
            "slug": "pause",
            "title": "In-Game Quick Access Blade",
            "caption": "Floating frosted HUD pill and right-hand Quick Access blade with emulator wordmark and artwork over the paused game.",
        },
        "mobile": {
            "slug": "mobile",
            "title": "Mobile Portrait",
            "caption": "Touch-first portrait layout with compact floating header, bottom navigation bar, and safe-area insets.",
            "system_tab": "All",
            "layout": "tiles",
        },
        "mobile_landscape": {
            "slug": "mobile-landscape",
            "title": "Mobile Landscape",
            "caption": "Horizontal phone and handheld layout pairing wide cover browsing with thumb-reachable bottom navigation.",
            "system_tab": "All",
            "layout": "showcase",
            "step_right": 9,
        },
    },
    {
        "id": "kart",
        "name": "KART",
        "tagline": "Collector cartridge rack and arcade cabinet OS",
        "description": (
            "Inspired by physical console collections and broadcast monitors, featuring "
            "molded cartridge shelves, cabinet marquees, shelf spines, a PVM monitor bay, "
            "and a right-hand Service Menu in game."
        ),
        "accent": "#e11d48",
        "views": [
            {
                "slug": "rack",
                "layout": "showcase",
                "title": "Rack",
                "caption": "Illuminated collector shelves displaying molded cartridge and disc shells with bottom console switch deck.",
                "system_tab": "All",
                "step_right": 1,
            },
            {
                "slug": "marquee",
                "layout": "hero",
                "title": "Marquee",
                "caption": "Arcade cabinet marquee header paired with a horizontal cartridge caddy and Hero backdrop.",
                "system_tab": "NES",
                "step_right": 0,
            },
            {
                "slug": "spines",
                "layout": "tiles",
                "title": "Spines",
                "caption": "Shelf-spine browser paired with Hero artwork and collector details on the right.",
                "system_tab": "Game Boy",
                "step_right": 0,
            },
            {
                "slug": "catalog",
                "layout": "list",
                "title": "Catalog & PVM Bay",
                "caption": "Structured hardware catalog paired with a recessed PVM preview bay.",
                "system_tab": "Master System",
                "step_right": 0,
            },
        ],
        "pause": {
            "slug": "pause",
            "title": "In-Game Service Menu",
            "caption": "Right-hand Service Menu blade with racing stripe, gold-framed cover art, and emulator wordmark leaving gameplay open.",
        },
        "mobile": {
            "slug": "mobile",
            "title": "Mobile Portrait",
            "caption": "Compact mobile cartridge rack adapting KART's tactile framing for one-handed touch navigation.",
            "system_tab": "Mega Drive",
            "layout": "showcase",
        },
        "mobile_landscape": {
            "slug": "mobile-landscape",
            "title": "Mobile Landscape",
            "caption": "Wide landscape handheld rack keeping cartridge art, console tabs, and quick launch buttons within thumb reach.",
            "system_tab": "All",
            "layout": "showcase",
            "step_right": 5,
        },
    },
    {
        "id": "folio",
        "name": "FOLIO",
        "tagline": "Editorial museum archive",
        "description": (
            "Typography-led gallery archive anchored by a collapsible Atelier Rail, crisp serif "
            "titles, double-ruled framing, emulator wordmarks, and a centered translucent theater "
            "card when paused."
        ),
        "accent": "#b45309",
        "views": [
            {
                "slug": "gallery",
                "layout": "showcase",
                "title": "Gallery & Spotlight",
                "caption": "Collapsible Atelier Rail alongside framed spotlight plates, serif typography, and emulator wordmark.",
                "system_tab": "All",
                "step_right": 9,
            },
            {
                "slug": "exhibition",
                "layout": "tiles",
                "title": "Exhibition Wall",
                "caption": "Balanced archival cover wall with warm editorial spacing and subtle focus rules.",
                "system_tab": "All",
                "step_right": 3,
            },
            {
                "slug": "dossier",
                "layout": "list",
                "title": "Index & Dossier",
                "caption": "Editorial game index paired with a full metadata dossier and Hero plate.",
                "system_tab": "Mega Drive",
                "step_right": 0,
            },
        ],
        "pause": {
            "slug": "pause",
            "title": "In-Game Theater Card",
            "caption": "Translucent centered glass card framed over the dimmed game with cover plate, Hero wash, and emulator wordmark.",
        },
        "mobile": {
            "slug": "mobile",
            "title": "Mobile Portrait",
            "caption": "Clean archival mobile sheet preserving FOLIO's typography and generous breathing room.",
            "system_tab": "Game Boy",
            "layout": "list",
        },
        "mobile_landscape": {
            "slug": "mobile-landscape",
            "title": "Mobile Landscape",
            "caption": "Horizontal editorial shelf adapting FOLIO's warm museum typography and framed art to widescreen phones.",
            "system_tab": "All",
            "layout": "showcase",
            "step_right": 9,
        },
    },
    {
        "id": "forge01",
        "name": "FORGE-01",
        "tagline": "Neo-retro industrial command deck",
        "description": (
            "Precision telemetry interface with chamfered steel panels, 5-LED compatibility "
            "meters, technical metadata readouts, and a machined left-hand pause rail."
        ),
        "accent": "#f97316",
        "views": [
            {
                "slug": "console",
                "layout": "list",
                "title": "Command Deck",
                "caption": "Split telemetry console with 5-LED compatibility meters, hardware tags, and quick launch controls.",
                "system_tab": "GBA",
                "step_right": 0,
            },
            {
                "slug": "hero",
                "layout": "showcase",
                "title": "Hero Telemetry",
                "caption": "Widescreen Hero telemetry bay with chamfered frames and rapid cartridge strip.",
                "system_tab": "N64",
                "step_right": 0,
            },
            {
                "slug": "wall",
                "layout": "tiles",
                "title": "Tactical Wall",
                "caption": "Chamfered tile grid with corner viewfinder focus indicators and compact system filter bar.",
                "system_tab": "All",
                "step_right": 1,
            },
        ],
        "pause": {
            "slug": "pause",
            "title": "In-Game Command Rail",
            "caption": "Machined left-hand control rail with chamfered focus bars, emulator wordmark, and live artwork header.",
        },
        "mobile": {
            "slug": "mobile",
            "title": "Mobile Portrait",
            "caption": "Industrial handheld layout with crisp telemetry badges and thumb-reachable controls.",
            "system_tab": "WonderSwan",
            "layout": "list",
        },
        "mobile_landscape": {
            "slug": "mobile-landscape",
            "title": "Mobile Landscape",
            "caption": "Widescreen industrial handheld layout displaying chamfered cards and system telemetry in horizontal orientation.",
            "system_tab": "All",
            "layout": "tiles",
            "step_right": 2,
        },
    },
]


class AgentSession:
    """Thin NDJSON client over `emuforge --agent`."""

    def __init__(self, binary: Path, data_dir: Path, xdg_data_home: Path):
        env = os.environ.copy()
        env["XDG_DATA_HOME"] = str(xdg_data_home)
        env["EMUFORGE_SOFTWARE_UI"] = "1"
        self.proc = subprocess.Popen(
            [str(binary), "--cpu", "--data-dir", str(data_dir), "--agent"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            bufsize=1,
            env=env,
        )
        assert self.proc.stdout
        greeting = json.loads(self.proc.stdout.readline())
        if greeting.get("event") != "hello":
            raise RuntimeError(f"unexpected agent greeting: {greeting}")

    def send(self, payload: dict) -> dict:
        assert self.proc.stdin and self.proc.stdout
        self.proc.stdin.write(json.dumps(payload) + "\n")
        self.proc.stdin.flush()
        line = self.proc.stdout.readline()
        if not line:
            err = self.proc.stderr.read() if self.proc.stderr else ""
            raise RuntimeError(f"agent exited unexpectedly while running {payload}: {err}")
        raw = json.loads(line)
        if "error" in raw:
            raise RuntimeError(f"agent error on {payload}: {raw['error']}")
        return raw.get("ok", raw)

    def close(self):
        try:
            self.send({"cmd": "quit"})
        except Exception:
            pass
        try:
            self.proc.terminate()
            self.proc.wait(timeout=5)
        except Exception:
            self.proc.kill()


def write_settings(
    data_dir: Path,
    roms_dir: Path,
    style: str,
    layout: str,
    mobile: bool = False,
):
    lines = [
        "# Showcase sandbox settings (offline, Auto OS dark/light polarity).",
        f"view = {layout}",
        f"style = {style}",
        "ambient_hero = on",
        "sgdb_heroes = on",
        "sgdb_logos = on",
        "sgdb_grids = off",
        "provider = regvault",
        "regions = world, usa, europe, japan",
        "fullscreen = off",
        f"mobile_mode = {'on' if mobile else 'off'}",
        "search_limit_tab = off",
        "online = off",
        "port1 = on|Auto|20|on|80|Default",
        "port2 = off|Auto|5|on|80|Default",
        f"roms = {roms_dir}",
    ]
    (data_dir / "settings.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")


def install_cores(cores_dir: Path, dst_cores: Path):
    """Copies installed `lib<eid>.so` files into `<sandbox>/cores/<eid>/` with `installed.json`."""
    dst_cores.mkdir(parents=True, exist_ok=True)
    for eid in SYS_TO_CORE.values():
        candidates = [
            cores_dir / eid / f"lib{eid}.so",
            cores_dir / f"lib{eid}.so",
            cores_dir / f"{eid}.so",
        ]
        src = next((p for p in candidates if p.is_file()), None)
        if not src:
            continue
        cdir = dst_cores / eid
        cdir.mkdir(parents=True, exist_ok=True)
        shutil.copy2(src, cdir / f"lib{eid}.so")
        meta_src = cores_dir / eid / "installed.json"
        if meta_src.is_file():
            shutil.copy2(meta_src, cdir / "installed.json")
        else:
            (cdir / "installed.json").write_text(
                json.dumps(
                    {
                        "emulator": eid,
                        "channel": "stable",
                        "tag": "0.1.0",
                        "date": "2026-12-15",
                        "library": f"lib{eid}.so",
                    }
                )
                + "\n",
                encoding="utf-8",
            )


def seed_homebrew_sandbox(
    binary: Path,
    homebrew_dir: Path,
    cores_dir: Path,
    sandbox_root: Path,
) -> tuple[Path, Path, Path]:
    """Stages a 100% offline, credential-free sandbox seeded from `emuforge/homebrew`."""
    data_dir = sandbox_root / "emuforge"
    xdg_dir = sandbox_root / "xdg"
    roms_dir = homebrew_dir / "roms"
    data_dir.mkdir(parents=True, exist_ok=True)
    xdg_dir.mkdir(parents=True, exist_ok=True)
    pictures_dir = data_dir / "pictures"
    pictures_dir.mkdir(parents=True, exist_ok=True)

    install_cores(cores_dir, data_dir / "cores")
    write_settings(data_dir, roms_dir, "deck", "showcase", mobile=False)

    # Boot once briefly so emuforge scans `roms/` and writes exact `files` rows & IDs into library.sqlite.
    agent = AgentSession(binary, data_dir, xdg_dir)
    try:
        agent.send({"cmd": "resize", "width": 1280, "height": 720, "dark_mode": True})
        for _ in range(15):
            time.sleep(0.08)
            agent.send({"cmd": "tick"})
    finally:
        agent.close()

    catalog = json.loads((homebrew_dir / "catalog.json").read_text(encoding="utf-8"))
    by_rom: dict[str, dict] = {}
    for item in catalog["games"]:
        full_rom = str((homebrew_dir / item["rom"]).resolve())
        by_rom[full_rom] = item

    db_path = data_dir / "library.sqlite"
    conn = sqlite3.connect(str(db_path))
    cur = conn.cursor()
    # Ensure meta tables exist even if worker didn't flush yet.
    cur.executescript(
        """
        CREATE TABLE IF NOT EXISTS meta_records (
            provider TEXT NOT NULL, key TEXT NOT NULL, record TEXT NOT NULL,
            day INTEGER NOT NULL, PRIMARY KEY (provider, key));
        CREATE TABLE IF NOT EXISTS meta_matches (
            system TEXT NOT NULL, game TEXT NOT NULL, provider TEXT NOT NULL, key TEXT,
            how TEXT NOT NULL, grp TEXT, day INTEGER NOT NULL,
            PRIMARY KEY (system, game, provider));
        CREATE TABLE IF NOT EXISTS meta_player (
            system TEXT NOT NULL, game TEXT NOT NULL, field TEXT NOT NULL, value TEXT NOT NULL,
            PRIMARY KEY (system, game, field));
        CREATE TABLE IF NOT EXISTS meta_pictures (
            url TEXT PRIMARY KEY, file TEXT, failed TEXT, day INTEGER NOT NULL);
        """
    )

    rows = cur.execute("SELECT path, system, id FROM files").fetchall()
    day = 20400
    seeded = 0
    now_ts = int(time.time())
    play_counts = {
        "gothicvania": (4, now_ts - 1800),
        "miniplanets": (6, now_ts - 7200),
        "nova-the-squirrel": (3, now_ts - 86400),
        "apotris": (9, now_ts - 3600),
        "ucity": (5, now_ts - 172800),
    }

    for fpath, system, game_id in rows:
        item = by_rom.get(str(Path(fpath).resolve()))
        if not item or not game_id:
            continue
        slug = item["slug"]

        # Copy cover, hero, logo directly into `<sandbox>/pictures/`.
        art_files = {}
        for slot, key_name, ext in (("cover", "art_grid", "webp"), ("hero", "art_hero", "webp"), ("logo", "art_logo", "png")):
            src = homebrew_dir / item[slot]
            if src.is_file():
                fname = f"hb-{slug}-{slot}.{ext}"
                shutil.copy2(src, pictures_dir / fname)
                url = f"local:{fname}"
                art_files[key_name] = (url, fname)
                cur.execute(
                    "INSERT OR REPLACE INTO meta_pictures (url, file, failed, day) VALUES (?, ?, NULL, ?)",
                    (url, fname, day),
                )

        # Insert high-confidence hub/homebrew Record (gives compatibility stage + full metadata).
        pics_json = []
        if "art_grid" in art_files:
            pics_json.append({"kind": "grid", "url": art_files["art_grid"][0]})
        if "art_hero" in art_files:
            pics_json.append({"kind": "hero", "url": art_files["art_hero"][0]})
        if "art_logo" in art_files:
            pics_json.append({"kind": "logo", "url": art_files["art_logo"][0]})

        rec = {
            "provider": "hub",
            "key": slug,
            "how": "hash",
            "confidence": 1.0,
            "credit": {
                "name": "emuforge/homebrew",
                "link": item["upstream"],
                "terms": item["license"],
            },
            "link": item["upstream"],
            "titles": {"en": item["title"]},
            "descriptions": {"en": item["description"]},
            "year": item["year"],
            "publisher": item["publisher"],
            "developer": item["developer"],
            "genres": item["genres"],
            "players": item["players"],
            "region": "World",
            "group": None,
            "ids": {},
            "pictures": pics_json,
            "stage": item["stage"],
            "measured": "2026-12-15",
            "docs": None,
            "pictures_allowed": True,
        }
        cur.execute(
            "INSERT OR REPLACE INTO meta_records (provider, key, record, day) VALUES (?, ?, ?, ?)",
            ("hub", slug, json.dumps(rec), day),
        )
        cur.execute(
            "INSERT OR REPLACE INTO meta_matches (system, game, provider, key, how, grp, day) VALUES (?, ?, ?, ?, ?, NULL, ?)",
            (system, game_id, "hub", slug, "hash", day),
        )

        # Pin artwork and title via `meta_player` so local art always takes top priority offline.
        player_fields = {
            "title": item["title"],
            "description": item["description"],
            "year": str(item["year"]),
            "developer": item["developer"],
            "publisher": item["publisher"],
            "genre": ", ".join(item["genres"]),
            "players": str(item["players"]),
        }
        for k, (url, _) in art_files.items():
            player_fields[k] = url
        for field, val in player_fields.items():
            cur.execute(
                "INSERT OR REPLACE INTO meta_player (system, game, field, value) VALUES (?, ?, ?, ?)",
                (system, game_id, field, val),
            )

        if slug in play_counts:
            plays, last_ts = play_counts[slug]
            cur.execute(
                "INSERT OR REPLACE INTO played (path, plays, last) VALUES (?, ?, ?)",
                (fpath, plays, last_ts),
            )
        seeded += 1

    conn.commit()
    conn.close()
    print(f"Seeded {seeded}/{len(catalog['games'])} homebrew entries into sandbox library.")
    return data_dir, xdg_dir, roms_dir


def _rect_box(r, pad_x: int = 8, pad_y: int = 6):
    if isinstance(r, (list, tuple)) and len(r) == 4:
        x, y, w, h = r
    elif isinstance(r, dict):
        x, y, w, h = r.get("x", 0), r.get("y", 0), r.get("w", 0), r.get("h", 0)
    else:
        return None
    if w <= 4 or h <= 4:
        return None
    return (int(x) - pad_x, int(y) - pad_y, int(x + w) + pad_x, int(y + h) + pad_y)


def redact_sensitive_regions(png_path: Path, snap: dict, extra_terms: list[str]) -> int:
    """Blurs any rendered element or text run containing a local username or secret token."""
    user = getpass.getuser().lower()
    terms = [t.lower() for t in extra_terms if t] + [user, "/home/", "api key", "client secret", "token"]
    boxes = []
    for el in snap.get("elements") or []:
        hay = " ".join(
            str(el.get(k) or "") for k in ("label", "value", "text", "description", "hint")
        ).lower()
        if any(t in hay for t in terms):
            box = _rect_box(el.get("rect"), 6, 4)
            if box:
                boxes.append(box)
    for tr in (snap.get("texts") or []) + (snap.get("text_runs") or []):
        hay = str(tr.get("text") or "").lower()
        if any(t in hay for t in terms):
            box = _rect_box(tr.get("rect"), 10, 6)
            if box:
                boxes.append(box)
    if not boxes:
        return 0
    im = Image.open(png_path).convert("RGBA")
    for x0, y0, x1, y1 in boxes:
        x0 = max(0, x0)
        y0 = max(0, y0)
        x1 = min(im.width, x1)
        y1 = min(im.height, y1)
        if x1 - x0 < 4 or y1 - y0 < 4:
            continue
        crop = im.crop((x0, y0, x1, y1)).filter(ImageFilter.GaussianBlur(radius=10))
        im.paste(crop, (x0, y0))
    im.save(png_path)
    return len(boxes)


def save_webp(png_path: Path, webp_path: Path, quality: int = 86) -> tuple[int, int]:
    im = Image.open(png_path)
    if im.mode != "RGB":
        im = im.convert("RGB")
    im.save(webp_path, format="WEBP", quality=quality, method=6)
    return im.size


def find_ref(snap: dict, label_contains: str, role: str | None = None) -> str | None:
    needle = label_contains.lower()
    exact_match = None
    partial_match = None
    for el in snap.get("elements") or []:
        if role and el.get("role") != role:
            continue
        lbl = str(el.get("label") or "").lower()
        ref = el.get("id") or el.get("ref")
        if not ref:
            continue
        if lbl == needle:
            exact_match = ref
            break
        if needle in lbl and partial_match is None:
            partial_match = ref
    return exact_match or partial_match


def pump_artwork(agent: AgentSession, tmp_dir: Path, rounds: int = 8):
    warmup = tmp_dir / "_warmup.png"
    agent.send({"cmd": "render_png", "path": str(warmup), "annotate": False})
    for _ in range(rounds):
        time.sleep(0.06)
        agent.send({"cmd": "tick"})
    warmup.unlink(missing_ok=True)


def select_system_tab(agent: AgentSession, tab_name: str, tmp_dir: Path | None = None):
    if not tab_name:
        return
    snap = agent.send({"cmd": "snapshot", "grid": False, "include_text": False})
    ref = find_ref(snap, tab_name, role="tab") or find_ref(snap, tab_name)
    if ref:
        agent.send({"cmd": "click_ref", "ref": ref})
        agent.send({"cmd": "settle"})
        if tmp_dir is not None:
            pump_artwork(agent, tmp_dir, rounds=6)


def align_portrait_bezel_game_frame(bezel_png: Path, raw_game_png: Path):
    """Aligns the live paused game frame into the top-half portrait bezel cutout.

    On Android/iOS, the platform renderer positions the game SurfaceView directly at
    `vp.game_rect`; headless `AgentHost::render_png` centers the game framebuffer vertically,
    so in portrait bezel mode we blit the exact live captured game frame into the detected
    cutout box while keeping the bezel chrome and corner handles intact.
    """
    im = Image.open(bezel_png).convert("RGB")
    w, h = im.size
    px = im.load()
    xs, ys = [], []
    for y in range(85, min(h, 460)):
        for x in range(w):
            r, g, b = px[x, y]
            if b > 170 and g > 130 and r < 110:
                xs.append(x)
                ys.append(y)
    if not xs or not ys:
        return
    ix0, iy0, ix1, iy1 = min(xs) + 3, min(ys) + 3, max(xs) - 2, max(ys) - 2
    iw, ih = ix1 - ix0, iy1 - iy0
    if iw < 100 or ih < 80:
        return

    game = Image.open(raw_game_png).convert("RGB")
    # Crop black pillarboxes from the raw live game frame.
    bbox = game.getbbox()
    if bbox:
        game = game.crop(bbox)
    game_fit = game.resize((iw, ih), Image.Resampling.NEAREST)
    im.paste(game_fit, (ix0, iy0))
    im.save(bezel_png)


def capture_dark_light_pair(
    agent: AgentSession,
    tmp_dir: Path,
    out_dir: Path,
    slug: str,
    width: int,
    height: int,
    scale: float = 1.0,
    touch: bool = False,
    redact_terms: list[str] | None = None,
    portrait_game_frame: Path | None = None,
) -> dict:
    dims = (width, height)
    for polarity, dark in (("dark", True), ("light", False)):
        agent.send(
            {
                "cmd": "resize",
                "width": width,
                "height": height,
                "scale": scale,
                "touch": touch,
                "dark_mode": dark,
            }
        )
        png_path = tmp_dir / f"{slug}-{polarity}.png"
        agent.send({"cmd": "settle"})
        agent.send({"cmd": "render_png", "path": str(png_path), "annotate": False})
        if portrait_game_frame is not None and portrait_game_frame.is_file():
            align_portrait_bezel_game_frame(png_path, portrait_game_frame)
        if redact_terms is not None:
            snap = agent.send({"cmd": "snapshot", "grid": False, "include_text": True})
            redact_sensitive_regions(png_path, snap, redact_terms)
        dims = save_webp(png_path, out_dir / f"{slug}-{polarity}.webp")
        png_path.unlink(missing_ok=True)
    return {
        "dark": f"{slug}-dark.webp",
        "light": f"{slug}-light.webp",
        "width": dims[0],
        "height": dims[1],
    }


def launch_demo_game_and_pause(
    agent: AgentSession,
    tmp_dir: Path,
    system_tab: str = "SNES",
    game_name: str = "Gothicvania",
    create_savestate: bool = False,
):
    pump_artwork(agent, tmp_dir, rounds=6)
    select_system_tab(agent, system_tab, tmp_dir)
    snap = agent.send({"cmd": "snapshot", "grid": False, "include_text": False})
    ref = find_ref(snap, game_name)
    if ref:
        agent.send({"cmd": "click_ref", "ref": ref})
    try:
        snap2 = agent.send({"cmd": "snapshot", "grid": False, "include_text": False})
        play_ref = find_ref(snap2, "Play", role="button") or find_ref(snap2, "Continue", role="button")
        if play_ref:
            agent.send({"cmd": "click_ref", "ref": play_ref})
        else:
            agent.send({"cmd": "key_press", "key": "Enter"})
    except RuntimeError as exc:
        if "in_game" not in str(exc):
            raise
    # Advance to the vivid Gothicvania title screen, then press Start to enter live gameplay.
    agent.send({"cmd": "step_frames", "frames": 150})
    agent.send({"cmd": "game_input", "buttons": ["start"]})
    agent.send({"cmd": "step_frames", "frames": 12})
    agent.send({"cmd": "game_input", "buttons": []})
    agent.send({"cmd": "step_frames", "frames": 120})
    agent.send({"cmd": "open_game_menu"})

    if create_savestate:
        snap = agent.send({"cmd": "snapshot", "grid": False, "include_text": False})
        ss_ref = find_ref(snap, "Save States")
        if ss_ref:
            agent.send({"cmd": "click_ref", "ref": ss_ref})
            agent.send({"cmd": "pad_press", "button": "south"})
            snap2 = agent.send({"cmd": "snapshot", "grid": False, "include_text": False})
            save_btn = find_ref(snap2, "Save to Slot") or find_ref(snap2, "Save")
            if save_btn:
                agent.send({"cmd": "click_ref", "ref": save_btn})
            # Advance forward briefly and populate Slot 2 too!
            agent.send({"cmd": "close_game_menu"})
            agent.send({"cmd": "game_input", "buttons": ["right"]})
            agent.send({"cmd": "step_frames", "frames": 90})
            agent.send({"cmd": "game_input", "buttons": []})
            agent.send({"cmd": "open_game_menu"})
            snap3 = agent.send({"cmd": "snapshot", "grid": False, "include_text": False})
            ss_ref3 = find_ref(snap3, "Save States")
            if ss_ref3:
                agent.send({"cmd": "click_ref", "ref": ss_ref3})
                agent.send({"cmd": "pad_press", "button": "right"})
                agent.send({"cmd": "pad_press", "button": "south"})
                snap4 = agent.send({"cmd": "snapshot", "grid": False, "include_text": False})
                save_btn2 = find_ref(snap4, "Save to Slot") or find_ref(snap4, "Save")
                if save_btn2:
                    agent.send({"cmd": "click_ref", "ref": save_btn2})


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument(
        "--homebrew-dir",
        type=Path,
        default=ROOT.parent / "homebrew",
        help="Path to emuforge/homebrew checkout (roms/, art/, catalog.json)",
    )
    ap.add_argument(
        "--cores-dir",
        type=Path,
        default=Path("/tmp/hb-test-cores"),
        help="Directory containing Linux x86_64 lib<eid>.so cores (flat or <eid>/lib<eid>.so)",
    )
    ap.add_argument(
        "--binary",
        type=Path,
        default=ROOT / "target" / "release" / "emuforge",
        help="Path to compiled emuforge binary",
    )
    ap.add_argument(
        "--out-dir",
        type=Path,
        default=ROOT / "showcase",
        help="Output directory for generated WebP files and manifest.json",
    )
    ap.add_argument(
        "--tarball",
        type=Path,
        default=None,
        help="Optional output path for emuforge-showcase.tar.gz release asset",
    )
    ap.add_argument("--demo-system", default="SNES", help="System tab for in-game pause captures")
    ap.add_argument("--demo-game", default="Gothicvania", help="Homebrew game title for in-game captures")
    args = ap.parse_args()

    if not args.binary.is_file():
        raise SystemExit(f"Binary not found at {args.binary} (run `cargo build --release --bin emuforge` first)")
    if not (args.homebrew_dir / "catalog.json").is_file():
        raise SystemExit(f"Homebrew catalog not found at {args.homebrew_dir / 'catalog.json'}")
    if not args.cores_dir.is_dir():
        raise SystemExit(f"Cores dir not found: {args.cores_dir}")

    out_dir = args.out_dir.resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    for old in out_dir.glob("*.webp"):
        old.unlink()

    manifest = {
        "generated_by": "tools/capture-showcase.py",
        "source": "emuforge/homebrew",
        "themes": [],
        "features": [],
    }

    with tempfile.TemporaryDirectory(prefix="emuforge-showcase-") as tmp:
        tmp_root = Path(tmp)
        data_dir, xdg_dir, roms_dir = seed_homebrew_sandbox(
            args.binary, args.homebrew_dir.resolve(), args.cores_dir.resolve(), tmp_root
        )
        png_tmp = tmp_root / "pngs"
        png_tmp.mkdir()

        # 1. Capture every theme's desktop views, in-game pause menu, and mobile portrait layout.
        for theme in THEMES:
            tid = theme["id"]
            print(f"=== Capturing theme: {theme['name']} ===")
            theme_out = {
                "id": tid,
                "name": theme["name"],
                "tagline": theme["tagline"],
                "description": theme["description"],
                "accent": theme["accent"],
                "shots": [],
            }

            for v in theme["views"]:
                slug = f"{tid}-{v['slug']}"
                write_settings(data_dir, roms_dir, tid, v["layout"], mobile=False)
                agent = AgentSession(args.binary, data_dir, xdg_dir)
                try:
                    agent.send({"cmd": "resize", "width": 1280, "height": 720, "dark_mode": True})
                    pump_artwork(agent, png_tmp, rounds=8)
                    select_system_tab(agent, v.get("system_tab", "All"), png_tmp)
                    for _ in range(v.get("step_right", 0)):
                        agent.send({"cmd": "pad_press", "button": "right"})
                    pump_artwork(agent, png_tmp, rounds=5)
                    pair = capture_dark_light_pair(agent, png_tmp, out_dir, slug, 1280, 720)
                finally:
                    agent.close()
                theme_out["shots"].append(
                    {"id": slug, "title": v["title"], "caption": v["caption"], "kind": "desktop", **pair}
                )
                print(f"  captured {slug} ({pair['width']}x{pair['height']})")

            # In-game Pause Menu over live paused homebrew game
            p = theme["pause"]
            pslug = f"{tid}-{p['slug']}"
            write_settings(data_dir, roms_dir, tid, "showcase", mobile=False)
            agent = AgentSession(args.binary, data_dir, xdg_dir)
            try:
                agent.send({"cmd": "resize", "width": 1280, "height": 720, "dark_mode": True})
                launch_demo_game_and_pause(
                    agent,
                    png_tmp,
                    system_tab=args.demo_system,
                    game_name=args.demo_game,
                    create_savestate=(tid == "deck"),
                )
                if tid == "deck":
                    agent.send({"cmd": "close_game_menu"})
                    agent.send({"cmd": "open_game_menu"})
                pair = capture_dark_light_pair(agent, png_tmp, out_dir, pslug, 1280, 720)
            finally:
                agent.close()
            theme_out["shots"].append(
                {"id": pslug, "title": p["title"], "caption": p["caption"], "kind": "desktop", **pair}
            )
            print(f"  captured {pslug} ({pair['width']}x{pair['height']})")

            # Mobile Portrait
            m = theme["mobile"]
            mslug = f"{tid}-{m['slug']}"
            write_settings(data_dir, roms_dir, tid, m["layout"], mobile=True)
            agent = AgentSession(args.binary, data_dir, xdg_dir)
            try:
                agent.send(
                    {"cmd": "resize", "width": 430, "height": 932, "scale": 1.0, "touch": True, "dark_mode": True}
                )
                pump_artwork(agent, png_tmp, rounds=8)
                select_system_tab(agent, m.get("system_tab", "All"), png_tmp)
                pair = capture_dark_light_pair(agent, png_tmp, out_dir, mslug, 430, 932, touch=True)
            finally:
                agent.close()
            theme_out["shots"].append(
                {"id": mslug, "title": m["title"], "caption": m["caption"], "kind": "mobile", **pair}
            )
            print(f"  captured {mslug} ({pair['width']}x{pair['height']})")

            # Mobile Landscape (932x430)
            ml = theme.get("mobile_landscape")
            if ml:
                mlslug = f"{tid}-{ml['slug']}"
                write_settings(data_dir, roms_dir, tid, ml["layout"], mobile=True)
                agent = AgentSession(args.binary, data_dir, xdg_dir)
                try:
                    agent.send(
                        {"cmd": "resize", "width": 932, "height": 430, "scale": 1.0, "touch": True, "dark_mode": True}
                    )
                    pump_artwork(agent, png_tmp, rounds=8)
                    select_system_tab(agent, ml.get("system_tab", "All"), png_tmp)
                    for _ in range(ml.get("step_right", 0)):
                        agent.send({"cmd": "pad_press", "button": "right"})
                    pump_artwork(agent, png_tmp, rounds=5)
                    pair = capture_dark_light_pair(agent, png_tmp, out_dir, mlslug, 932, 430, touch=True)
                finally:
                    agent.close()
                theme_out["shots"].append(
                    {
                        "id": mlslug,
                        "title": ml["title"],
                        "caption": ml["caption"],
                        "kind": "mobile-landscape",
                        **pair,
                    }
                )
                print(f"  captured {mlslug} ({pair['width']}x{pair['height']})")

            manifest["themes"].append(theme_out)

        # 2. Capture shared feature highlights
        print("=== Capturing shared feature highlights ===")

        # 2a. Settings -> Appearance
        write_settings(data_dir, roms_dir, "deck", "showcase", mobile=False)
        agent = AgentSession(args.binary, data_dir, xdg_dir)
        try:
            agent.send({"cmd": "resize", "width": 1280, "height": 720, "dark_mode": True})
            pump_artwork(agent, png_tmp, rounds=4)
            snap0 = agent.send({"cmd": "snapshot", "grid": False, "include_text": False})
            s_ref = find_ref(snap0, "Settings", role="button")
            if s_ref:
                agent.send({"cmd": "click_ref", "ref": s_ref})
            snap = agent.send({"cmd": "snapshot", "grid": False, "include_text": False})
            app_ref = find_ref(snap, "Appearance")
            if app_ref:
                agent.send({"cmd": "click_ref", "ref": app_ref})
            pair = capture_dark_light_pair(agent, png_tmp, out_dir, "feature-appearance", 1280, 720, redact_terms=[])
        finally:
            agent.close()
        manifest["features"].append(
            {
                "id": "feature-appearance",
                "category": "Display & Themes",
                "title": "Appearance & Dynamic Emulator Palettes",
                "caption": "Switch live between all included interface shells, Dark/Light/Custom palettes, Ambient Hero backdrops, Mobile Mode, and 21 official emulator color schemes.",
                "kind": "desktop",
                **pair,
            }
        )
        print("  captured feature-appearance")

        # 2a-bis. In-game portrait and landscape bezelled touch controls
        write_settings(data_dir, roms_dir, "deck", "showcase", mobile=True)
        agent = AgentSession(args.binary, data_dir, xdg_dir)
        try:
            agent.send({"cmd": "resize", "width": 932, "height": 430, "scale": 1.0, "touch": True, "dark_mode": True})
            launch_demo_game_and_pause(
                agent,
                png_tmp,
                system_tab=args.demo_system,
                game_name=args.demo_game,
                create_savestate=False,
            )
            # Capture the clean live gameplay frame right before entering the touch bezel overlay
            # so portrait bezel mode aligns the game viewport accurately inside the top cutout.
            raw_game_png = png_tmp / "_touch_live_game.png"
            agent.send({"cmd": "close_game_menu"})
            agent.send({"cmd": "render_png", "path": str(raw_game_png), "annotate": False})
            agent.send({"cmd": "open_game_menu"})

            snap = agent.send({"cmd": "snapshot", "grid": False, "include_text": False})
            cref = find_ref(snap, "Controls")
            if cref:
                agent.send({"cmd": "click_ref", "ref": cref})
            snap2 = agent.send({"cmd": "snapshot", "grid": False, "include_text": False})
            bref = find_ref(snap2, "TouchMode(Bezel)")
            if bref:
                agent.send({"cmd": "click_ref", "ref": bref})
            snap3 = agent.send({"cmd": "snapshot", "grid": False, "include_text": False})
            fref = find_ref(snap3, "TouchFullscreen(true)")
            if fref:
                agent.send({"cmd": "click_ref", "ref": fref})
            pair_land = capture_dark_light_pair(
                agent, png_tmp, out_dir, "feature-mobile-touch-landscape", 932, 430, touch=True
            )
            pair_port = capture_dark_light_pair(
                agent,
                png_tmp,
                out_dir,
                "feature-mobile-touch-portrait",
                430,
                932,
                touch=True,
                portrait_game_frame=raw_game_png,
            )
            raw_game_png.unlink(missing_ok=True)
        finally:
            agent.close()
        manifest["features"].append(
            {
                "id": "feature-mobile-touch-portrait",
                "category": "Touch Controls",
                "title": "Portrait Bezel Touch Controls",
                "caption": "Console-themed portrait handheld deck with tactile D-pad, face buttons, shoulders, and live 1:1 layout editing.",
                "kind": "mobile",
                **pair_port,
            }
        )
        manifest["features"].append(
            {
                "id": "feature-mobile-touch-landscape",
                "category": "Touch Controls",
                "title": "Landscape Bezel Touch Controls",
                "caption": "Widescreen horizontal bezel and translucent overlay touch controls with direct 1:1 drag-and-resize editing over the live game.",
                "kind": "mobile-landscape",
                **pair_land,
            }
        )
        print("  captured feature-mobile-touch-portrait + feature-mobile-touch-landscape")

        # 2b. Settings -> Controllers
        write_settings(data_dir, roms_dir, "deck", "showcase", mobile=False)
        agent = AgentSession(args.binary, data_dir, xdg_dir)
        try:
            agent.send({"cmd": "resize", "width": 1280, "height": 720, "dark_mode": True})
            pump_artwork(agent, png_tmp, rounds=4)
            snap0 = agent.send({"cmd": "snapshot", "grid": False, "include_text": False})
            s_ref = find_ref(snap0, "Settings", role="button")
            if s_ref:
                agent.send({"cmd": "click_ref", "ref": s_ref})
            snap = agent.send({"cmd": "snapshot", "grid": False, "include_text": False})
            ctrl_ref = find_ref(snap, "Controllers")
            if ctrl_ref:
                agent.send({"cmd": "click_ref", "ref": ctrl_ref})
            pair = capture_dark_light_pair(agent, png_tmp, out_dir, "feature-controllers", 1280, 720, redact_terms=[])
        finally:
            agent.close()
        manifest["features"].append(
            {
                "id": "feature-controllers",
                "category": "Controllers & Per-Platform Input",
                "title": "Controller Configuration & Per-Port Profiles",
                "caption": "Configure up to four controller ports with deadzones, rumble strength, named profiles, and guided per-console remapping.",
                "kind": "desktop",
                **pair,
            }
        )
        print("  captured feature-controllers")

        # 2c. In-game Save States page with real captured thumbnails
        write_settings(data_dir, roms_dir, "folio", "showcase", mobile=False)
        agent = AgentSession(args.binary, data_dir, xdg_dir)
        try:
            agent.send({"cmd": "resize", "width": 1280, "height": 720, "dark_mode": True})
            launch_demo_game_and_pause(
                agent,
                png_tmp,
                system_tab=args.demo_system,
                game_name=args.demo_game,
                create_savestate=True,
            )
            pair = capture_dark_light_pair(agent, png_tmp, out_dir, "feature-savestates", 1280, 720)
        finally:
            agent.close()
        manifest["features"].append(
            {
                "id": "feature-savestates",
                "category": "Saves & Library",
                "title": "Visual Savestate Slots & Save Backups",
                "caption": "Ten visual savestate slots per game with live captured thumbnails, timestamps, and automatic battery-save backups on load.",
                "kind": "desktop",
                **pair,
            }
        )
        print("  captured feature-savestates")

        # 2d. In-game Controls diagram (live core SVG remapper)
        write_settings(data_dir, roms_dir, "deck", "showcase", mobile=False)
        agent = AgentSession(args.binary, data_dir, xdg_dir)
        try:
            agent.send({"cmd": "resize", "width": 1280, "height": 720, "dark_mode": True})
            launch_demo_game_and_pause(
                agent,
                png_tmp,
                system_tab=args.demo_system,
                game_name=args.demo_game,
                create_savestate=False,
            )
            snap = agent.send({"cmd": "snapshot", "grid": False, "include_text": False})
            cref = find_ref(snap, "Controls")
            if cref:
                agent.send({"cmd": "click_ref", "ref": cref})
            pair = capture_dark_light_pair(agent, png_tmp, out_dir, "feature-ingame-controls", 1280, 720)
        finally:
            agent.close()
        manifest["features"].append(
            {
                "id": "feature-ingame-controls",
                "category": "Controllers & Per-Platform Input",
                "title": "Live Console Controller Diagram",
                "caption": "Every forge-c core ships its own SVG controller diagram directly to the frontend for visual button and analog remapping per game or platform.",
                "kind": "desktop",
                **pair,
            }
        )
        print("  captured feature-ingame-controls")

        # 2e. Settings -> Library (auto-redacts any local user path)
        write_settings(data_dir, roms_dir, "deck", "showcase", mobile=False)
        agent = AgentSession(args.binary, data_dir, xdg_dir)
        try:
            agent.send({"cmd": "resize", "width": 1280, "height": 720, "dark_mode": True})
            pump_artwork(agent, png_tmp, rounds=4)
            snap0 = agent.send({"cmd": "snapshot", "grid": False, "include_text": False})
            s_ref = find_ref(snap0, "Settings", role="button")
            if s_ref:
                agent.send({"cmd": "click_ref", "ref": s_ref})
            snap = agent.send({"cmd": "snapshot", "grid": False, "include_text": False})
            lib_ref = find_ref(snap, "Library")
            if lib_ref:
                agent.send({"cmd": "click_ref", "ref": lib_ref})
            pair = capture_dark_light_pair(
                agent,
                png_tmp,
                out_dir,
                "feature-library",
                1280,
                720,
                redact_terms=[str(roms_dir)],
            )
        finally:
            agent.close()
        manifest["features"].append(
            {
                "id": "feature-library",
                "category": "Saves & Library",
                "title": "Library Folders & Region Priority",
                "caption": "Auto-discover ES-DE and No-Intro ROM folders, configure preferred region ordering, and control metadata providers and offline mode.",
                "kind": "desktop",
                **pair,
            }
        )
        print("  captured feature-library")

    manifest_path = out_dir / "manifest.json"
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    total_shots = sum(len(t["shots"]) for t in manifest["themes"]) + len(manifest["features"])
    print(f"\nWrote {manifest_path} ({total_shots} Dark/Light pairs = {total_shots * 2} WebP files).")

    if args.tarball:
        tb = args.tarball.resolve()
        tb.parent.mkdir(parents=True, exist_ok=True)
        with tarfile.open(tb, "w:gz") as tf:
            tf.add(manifest_path, arcname="manifest.json")
            for wp in sorted(out_dir.glob("*.webp")):
                tf.add(wp, arcname=wp.name)
        print(f"Packed release asset: {tb} ({tb.stat().st_size / 1e6:.2f} MB)")


if __name__ == "__main__":
    main()
