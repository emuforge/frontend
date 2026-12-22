#!/usr/bin/env python3
"""Goes through the app's screens on an Android phone that is connected with adb, and takes their pictures.

    tools/phone-check.py --serial SERIAL --app-id ID --twin target/release/emuforge --roms FOLDER --out FOLDER
                         [--apk APK] [--style deck|kart|folio|forge01]... [--turn portrait|landscape]...

FOLDER has a folder of games for each system, as the app's own `games` has; use a few small ones. The app
is one with an id of its own (docs/development.md), never the one that somebody plays with: its settings
are written, and nothing else on the phone is touched but the turning of the screen, which is put back.

A second copy of the app runs here with `--agent`, at the phone's size, with the same games and settings.
It says where each button is, so that the phone is tapped by a button's name. Every tap is sent only while
the app is in front, and so is every picture.
"""

import argparse
import json
import os
import pathlib
import re
import shutil
import subprocess
import tempfile
import time

OWNERS = "org.emuforge.frontend"
STYLES = ("deck", "kart", "folio", "forge01")
# A name, and the buttons that lead there from the landing.
SCREENS = (("landing", ()), ("systems", ("Systems",)), ("search", ("Search",)), ("settings", ("Settings",)))


class NotInFront(Exception):
    pass


class Phone:
    def __init__(self, serial, app):
        self.adb = [shutil.which("adb") or str(pathlib.Path.home() / "Android/Sdk/platform-tools/adb"), "-s", serial]
        self.app = app
        self.files = f"/sdcard/Android/data/{app}/files"

    def run(self, *args, **more):
        return subprocess.run([*self.adb, *args], check=True, capture_output=True, **more).stdout

    def shell(self, line):
        return self.run("shell", line, text=True).strip()

    def in_front(self):
        return f" {self.app}/" in self.shell("dumpsys window | grep mCurrentFocus")

    def input(self, *what):
        """The look and the input are one command on the phone, so nothing comes between them."""
        said = self.shell(f"if dumpsys window | grep 'mCurrentFocus=.* {self.app}/' > /dev/null; "
                          f"then input {' '.join(map(str, what))}; else echo away; fi")
        if said:
            raise NotInFront(f"{self.app} is not in front ({said}): nothing was sent")

    def start(self):
        self.shell(f"am start -W -n {self.app}/org.emuforge.app.ForgeActivity")
        time.sleep(1.5)

    def stop(self):
        self.shell(f"am force-stop {self.app}")

    def keyboard(self):
        return "mInputShown=true" in self.shell("dumpsys input_method | grep mInputShown || true")

    def turn(self, way):
        self.shell("settings put system accelerometer_rotation 0; "
                   f"settings put system user_rotation {int(way == 'landscape')}")
        time.sleep(1.5)

    def picture(self, to):
        if not self.in_front():
            raise NotInFront(f"{self.app} is not in front: no picture")
        png = self.run("exec-out", "screencap -p")
        if not self.in_front():
            raise NotInFront(f"{self.app} went from the front: no picture")
        pathlib.Path(to).write_bytes(png)

    def display(self, way):
        """The size of the window, the pixels of a dp and the edges to keep free, as the app is told."""
        w, h = map(int, re.findall(r"(\d+)x(\d+)", self.shell("wm size"))[-1])
        w, h = (max(w, h), min(w, h)) if way == "landscape" else (min(w, h), max(w, h))
        scale = int(re.findall(r"\d+", self.shell("wm density"))[-1]) / 160
        edges = [0, 0, 0, 0]
        kinds = "navigationBars|displayCutout"
        for l, t, r, b in re.findall(rf"InsetsSource id=\w+ type=(?:{kinds}) frame=\[(\d+),(\d+)\]\[(\d+),(\d+)\]",
                                     self.shell("dumpsys window displays")):
            l, t, r, b = int(l), int(t), int(r), int(b)
            if r <= l or b <= t or r > w or b > h:
                continue
            at = (1 if t == 0 else 3) if r - l > b - t else (0 if l == 0 else 2)
            edges[at] = max(edges[at], min(r - l, b - t))
        return (w, h), scale, edges


class Twin:
    def __init__(self, exe, data):
        # The cores keep their saves and settings beside the app's: not this computer's own ones.
        own = {**os.environ, "XDG_DATA_HOME": f"{data}/share", "XDG_CONFIG_HOME": f"{data}/config",
               "XDG_CACHE_HOME": f"{data}/cache"}
        self.process = subprocess.Popen([exe, "--data-dir", data, "--agent"], stdin=subprocess.PIPE, env=own,
                                        stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, bufsize=1)
        self.process.stdout.readline()

    def ask(self, cmd, **more):
        self.process.stdin.write(json.dumps({"cmd": cmd, **more}) + "\n")
        self.process.stdin.flush()
        answer = json.loads(self.process.stdout.readline())
        if "ok" not in answer:
            raise RuntimeError(f"{cmd}: {answer}")
        return answer["ok"]

    def seen(self):
        self.ask("settle")
        return self.ask("snapshot", include_text=True)

    def has(self, label):
        return any((e.get("label") or "").lower() == label.lower() for e in self.seen()["elements"])

    def where(self, label):
        seen = self.seen()
        for of, key in ((seen["elements"], "label"), (seen.get("texts", []), "text")):
            for one in of:
                if (one.get(key) or "").lower() == label.lower():
                    x, y, w, h = one["rect"]
                    return x + w / 2, y + h / 2
        raise KeyError(f"there is no {label!r}: {[e.get('label') for e in seen['elements']]}")

    def close(self):
        self.process.terminate()
        self.process.wait()


class Both:
    """The phone and its twin, on the same screen."""

    def __init__(self, phone, twin):
        self.phone, self.twin = phone, twin

    def tap(self, label, wait=0.8):
        x, y = self.twin.where(label)
        self.phone.input("tap", int(x), int(y))
        self.twin.ask("tap", x=x, y=y)
        time.sleep(wait)

    def back(self, wait=0.6):
        # The first Back closes only the system's keyboard.
        for _ in range(1 + self.phone.keyboard()):
            self.phone.input("keyevent", 4)
            time.sleep(wait)
        # On a computer "close" is the window's, and leaves the settings open.
        if self.twin.has("Back"):
            x, y = self.twin.where("Back")
            self.twin.ask("tap", x=x, y=y)
        else:
            self.twin.ask("close")

    def turn(self, way):
        self.phone.turn(way)
        (w, h), scale, edges = self.phone.display(way)
        self.twin.ask("resize", width=w, height=h, scale=scale, insets=edges, touch=True, dark_mode=True)


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("--serial", required=True)
    args.add_argument("--app-id", required=True)
    args.add_argument("--twin", required=True)
    args.add_argument("--roms", required=True)
    args.add_argument("--out", required=True)
    args.add_argument("--apk")
    args.add_argument("--style", action="append", choices=STYLES)
    args.add_argument("--turn", action="append", choices=("portrait", "landscape"))
    args = args.parse_args()
    if args.app_id == OWNERS:
        raise SystemExit(f"{OWNERS} is the app that people play with: build one with an id of its own")
    phone = Phone(args.serial, args.app_id)
    out = pathlib.Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    before = {name: phone.shell(f"settings get system {name}") for name in ("accelerometer_rotation", "user_rotation")}
    if args.apk:
        phone.run("install", "-r", args.apk)
    try:
        phone.start()
        phone.stop()
        for system in sorted(p for p in pathlib.Path(args.roms).iterdir() if p.is_dir()):
            phone.run("push", f"{system}/.", f"{phone.files}/games/{system.name}/")
        for style in args.style or STYLES:
            with tempfile.TemporaryDirectory(prefix="emuforge-twin-") as data:
                settings = pathlib.Path(data, "settings.txt")
                settings.write_text(f"view = tiles\nstyle = {style}\nonline = off\n")
                for system in pathlib.Path(args.roms).iterdir():
                    shutil.copytree(system, pathlib.Path(data, "games", system.name))
                phone.stop()
                phone.run("push", str(settings), f"{phone.files}/settings.txt")
                # A phone's app has the whole screen, and no buttons of a window.
                settings.write_text(settings.read_text() + "fullscreen = on\n")
                phone.start()
                twin = Twin(args.twin, data)
                try:
                    both = Both(phone, twin)
                    for way in args.turn or ("portrait", "landscape"):
                        both.turn(way)
                        for name, path in SCREENS:
                            if not all(map(twin.has, path)):
                                print(f"{style:8} {way:9} {name:9} no button for it on the landing")
                                continue
                            for label in path:
                                both.tap(label)
                            phone.picture(out / f"{style}-{way}-{name}.png")
                            # In the search the copy has its own small keys, and the phone the system's keyboard.
                            lints = [l["message"] for l in twin.seen().get("lints", []) if l.get("code") != "small_touch_target" or name != "search"]
                            print(f"{style:8} {way:9} {name:9} {len(lints)} lints", *lints, sep="\n    ")
                            if path:
                                both.back()
                finally:
                    twin.close()
        crashes = phone.shell(f"logcat -d -b crash | grep -c '{args.app_id}' || true")
        print("crashes in the log:", crashes)
    finally:
        phone.stop()
        for name, value in before.items():
            phone.shell(f"settings put system {name} {value}")


if __name__ == "__main__":
    main()
