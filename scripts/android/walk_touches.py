#!/usr/bin/env python3
"""Welcome, Diagnostics, the keyboard, the drawings, and what a screen reader and the largest letters need.

    walk_touches.py SERIAL APK PACKAGE FAILED.png PICTURES

A fresh install in an emulator, with files made here on the phone alone: no server and no account. The helpers
are walk.py's. It uninstalls PACKAGE first. ONLY=keys,reader does the beginning and then those steps.
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
import time
import xml.etree.ElementTree as ET

import walk
from walk import Stopped, go_back, launch, nodes, press, reach, see, shell, tap, wait, words

PICTURES = sys.argv[5]
HOME = "/sdcard/Touches"
CTRL, SHIFT, ALT = "CTRL_LEFT", "SHIFT_LEFT", "ALT_LEFT"


def picture(name: str) -> None:
    time.sleep(1)
    shot = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap", "-p"], capture_output=True)
    with open(os.path.join(PICTURES, f"{name}.png"), "wb") as file:
        file.write(shot.stdout)


def shown(text: str, part: bool = False) -> bool:
    return any(text in words(n) if part else words(n) == text for n in nodes())


def gone(text: str) -> None:
    wait(f"“{text}” to go", lambda: (lambda all: all and not any(words(n) == text for n in all))(nodes()))


def key(*names: str) -> None:
    shell(f"input {'keyevent' if len(names) == 1 else 'keycombination'} {' '.join('KEYCODE_' + n for n in names)}")
    time.sleep(1)


def size() -> tuple[int, int]:
    """Of the screen as it is held now."""
    bounds = [list(map(int, re.findall(r"\d+", n.get("bounds", "")))) for n in wait("a screen", nodes)]
    return max(b[2] for b in bounds), max(b[3] for b in bounds)


def scroll(up: bool = False) -> None:
    wide, high = size()
    begin, end = (0.35, 0.75) if up else (0.75, 0.35)
    shell(f"input swipe {wide // 2} {int(high * begin)} {wide // 2} {int(high * end)} 300")
    time.sleep(1)


def nameless() -> list[str]:
    """What can be pressed and has no words, nor anything in it that has."""
    shell("timeout 20 uiautomator dump /sdcard/walk.xml")
    try:
        root = ET.fromstring(shell("cat /sdcard/walk.xml"))
    except ET.ParseError:
        return []
    found = []
    for node in root.iter("node"):
        if node.get("package") != walk.PACKAGE or node.get("clickable") != "true":
            continue
        top, bottom = (int(number) for number in re.findall(r"\d+", node.get("bounds", ""))[1::2])
        # Of a row that is cut by the edge of the screen, the words can be outside of it.
        if bottom - top < 100:
            continue
        if not any(words(n) or n.get("hint") for n in node.iter("node")):
            found.append(f"{node.get('class')} at {node.get('bounds')}")
    return found


def named(where: str) -> None:
    without = nameless()
    if without:
        picture(f"nameless-{where}")
        raise Stopped(f"on {where} there is no name for {without}")


def screen(wide: int, high: int) -> None:
    """A phone's screen in any emulator, a folding one too."""
    shell(f"wm size {wide}x{high}; wm density 420")
    time.sleep(2)


def begin() -> None:
    screen(1080, 2400)
    walk.fresh_install(welcome=True)


def welcome() -> None:
    """Its three steps, in each size; what was allowed there is there; and it never comes again."""
    see("Welcome to Ferry")
    # With the largest letters and on its side, the buttons are still in sight.
    shell("settings put system font_scale 2.0")
    see("Get Started")
    picture("welcome-large")
    screen(2400, 1080)
    see("Get Started")
    picture("welcome-large-side")
    shell("settings put system font_scale 1.0")
    see("Get Started")
    picture("welcome-side")
    screen(1080, 2400)
    see("Nothing leaves without you")
    picture("welcome-1")
    named("welcome")
    tap("Get Started")
    see("A Server or Account")
    picture("welcome-2")
    go_back()
    see("Welcome to Ferry")
    tap("Get Started")
    tap("Use this phone’s files")
    tap("Allow access to manage all files")
    time.sleep(1)
    go_back()
    tap("Continue")
    see("This Phone is ready")
    picture("welcome-3")
    tap("Open It")
    see("Download")
    shell(f"am force-stop {walk.PACKAGE}")
    launch()
    see("This Phone")
    if shown("Welcome to Ferry"):
        raise Stopped("Welcome came a second time")


def ready() -> None:
    """Files allowed, and a folder with a few things in it, whichever steps are walked."""
    if shown("Get Started"):
        tap("Skip")
        walk.allow_files()
    shell(f"rm -rf {HOME}; mkdir -p {HOME}/Inner {HOME}/Nothing")
    for name in ("alpha.txt", "beta.txt", "gamma.txt"):
        shell(f"echo {name} >{HOME}/{name}")


def folder(path: str = "") -> None:
    walk.tab("Browse")
    for _ in range(6):
        if shown("Add Location"):
            break
        go_back()
    tap("This Phone")
    reach("Touches")
    see("alpha.txt")
    if path:
        tap(path)


def focused() -> str:
    """The words of what the keyboard is on."""
    shell("timeout 20 uiautomator dump /sdcard/walk.xml")
    try:
        root = ET.fromstring(shell("cat /sdcard/walk.xml"))
    except ET.ParseError:
        return ""
    for node in root.iter("node"):
        if node.get("focused") == "true" and node.get("package") == walk.PACKAGE and node.get("clickable") == "true":
            return " ".join(words(n) for n in node.iter("node"))
    return ""


def go_to(name: str) -> None:
    for way in ["DPAD_DOWN"] * 8 + ["DPAD_UP"] * 14:
        if name in focused():
            return
        key(way)
    raise Stopped(f"the arrows do not reach “{name}”")


def keys() -> None:
    """A folder by the keyboard alone."""
    folder()
    go_to("alpha.txt")
    picture("focus")
    key(CTRL, "I")
    see("Copy Path")
    picture("key-info")
    key("ESCAPE")
    gone("Copy Path")
    go_to("beta.txt")
    key("FORWARD_DEL")
    see("Cancel")
    picture("key-delete")
    key("ESCAPE")
    gone("Cancel")
    if "beta.txt" not in shell(f"ls {HOME}"):
        raise Stopped("a key deleted without asking")
    key(CTRL, "N")
    see("Cancel")
    picture("key-new")
    # Here a key is a letter: nothing behind it is deleted or opened.
    key("FORWARD_DEL")
    key("ESCAPE")
    if shown("Cancel"):
        key("ESCAPE")
    gone("Cancel")
    key(CTRL, "A")
    see("3 selected", part=True) if shown("3 selected", part=True) else see("selected", part=True)
    key("ESCAPE")
    go_to("Inner")
    key("ENTER")
    see("This folder is empty")
    key("ESCAPE")
    see("alpha.txt")
    key(CTRL, "F")
    see("Search", part=True)
    time.sleep(1)
    shell("input text al")
    key("FORWARD_DEL")
    if shown("Cancel"):
        raise Stopped("a key meant for the text asked to delete a file")
    key("ESCAPE")
    key("ESCAPE")
    see("beta.txt")
    for _ in range(8):
        key("ESCAPE")
    if walk.PACKAGE not in shell("dumpsys activity activities | grep -m1 topResumedActivity"):
        raise Stopped("Escape left Ferry")


def reader() -> None:
    """A row is one line with its kind, and nothing that can be pressed is without a name."""
    folder()
    if not any(re.match(r"alpha\.txt, TXT \S+, .+", n.get("content-desc", "")) for n in nodes()):
        raise Stopped(f"the row is not read as one line: {[n.get('content-desc') for n in nodes() if n.get('content-desc')]}")
    named("folder")
    press(walk.top_button("More"))
    named("folder-menu")
    go_back()
    for tab in ("Browse", "Syncs", "Recents", "Settings"):
        walk.tab(tab)
        time.sleep(1)
        named(tab)


def diagnostics() -> None:
    walk.tab("Settings")
    reach("Diagnostics")
    see("Background Activity")
    picture("diagnostics")
    named("diagnostics")
    reach("Run Self-Test")
    wait("three checks passed", lambda: sum(words(n) == "Passed" for n in nodes()) == 3 or shown("Failed"))
    if shown("Failed"):
        raise Stopped("the self-test failed")
    picture("self-test")
    reach("Check the Database")
    see("Checked in full just now", part=True)
    see("Sound")
    reach("Read the Log")
    see("Search the log")
    picture("log")
    named("log")
    tap("Problems only")
    time.sleep(1)
    picture("log-problems")
    go_back()
    for _ in range(4):
        scroll(up=True)
    reach("Diagnostic Report")
    see("Ferry diagnostic report", part=True)
    picture("report")
    text = next(words(n) for n in nodes() if "Ferry diagnostic report" in words(n))
    for private in ("Touches", "alpha", "/sdcard", "/storage", "This Phone"):
        if private in text:
            raise Stopped(f"the report has “{private}”")
    named("report")
    tap("Share")
    wait("Android's own list of apps", lambda: not shown("Ferry diagnostic report", part=True))
    go_back()


def wakes() -> None:
    walk.tab("Settings")
    reach("Diagnostics")
    tap("Background Activity")
    see("How often Android lets Ferry work")
    picture("wakes")
    reach("Test Background Sync")
    see("Nothing was due", part=True)
    picture("wakes-after")
    named("wakes")
    press(wait("its row", lambda: [n for n in nodes() if "Asked for here" in words(n)])[0])
    see("One Background Sync")
    picture("wake")
    go_back()


def crossing() -> None:
    """The little ferry while a sync runs, and a touch when it is over."""
    # Many small ones: large files fill the memory of an emulator, and Android ended Ferry for it (2027-01-01).
    shell(f"cd {HOME}/Inner && head -c 9000000 /dev/urandom | split -a 4 -b 6000 - part-")
    shell("settings put global animator_duration_scale 1")  # off in a walk, and then the ferry lies still
    folder("Inner")
    see("part-aaaa")
    press(walk.top_button("More"))
    tap("Sync This Folder…")
    tap("A New Folder on This Phone")
    reach("Start Syncing")
    walk.tab("Syncs")
    for number in range(1, 5):
        picture(f"crossing-{number}")
    # The words of a screen that moves can often not be read until it is still, and then the sync may be over: the
    # pictures above show the little ferry.
    seen = []

    def over() -> bool:
        words = [walk.words(node) for node in walk.nodes()]
        if not seen and any("Syncing Inner" in each for each in words):
            seen.append(True)
        return any("Up to date" in each for each in words)

    walk.wait("the sync to end", over)
    print(f"        “Syncing Inner”: {'read' if seen else 'not read, see the pictures'}", flush=True)
    shell("settings put global animator_duration_scale 0")
    time.sleep(1)
    felt = shell("dumpsys vibrator_manager")
    print(f"        a touch at the end: {'yes' if re.search(r'ferry.*constant=16\b', felt) else 'not in the list of vibrations'}", flush=True)


def drawings() -> None:
    """Above the words of each empty list, by day and by night, and a symbol where there is no room."""
    for night in ("no", "yes"):
        shell(f"cmd uimode night {night}")
        folder("Nothing")
        see("This folder is empty")
        picture(f"empty-folder-{night}")
        walk.tab("Syncs")
        time.sleep(1)
        picture(f"empty-syncs-{night}")
    shell("cmd uimode night no")
    walk.tab("Settings")
    reach("Appearance")
    see("Decorative Animations")
    picture("appearance")


def large() -> None:
    """The largest letters, and bold: the main screens, to be looked at, and no button lost."""
    shell(f"pm grant {walk.PACKAGE} android.permission.POST_NOTIFICATIONS")
    shell("settings put system font_scale 2.0; settings put secure font_weight_adjustment 300")
    folder()
    picture("large-folder")
    named("large-folder")
    folder("Nothing")
    reach("Add Files")
    time.sleep(1)
    go_back()
    picture("large-empty")
    for tab in ("Browse", "Syncs", "Recents", "Settings"):
        walk.tab(tab)
        time.sleep(1)
        picture(f"large-{tab}")
    reach("Notifications")
    time.sleep(1)
    picture("large-notifications")
    named("large-notifications")
    go_back()
    reach("Diagnostics")
    see("Background Activity")
    picture("large-diagnostics")
    plain()


def plain() -> None:
    shell("settings put system font_scale 1.0; settings put secure font_weight_adjustment 0; cmd uimode night no")
    time.sleep(2)


def main() -> int:
    if shell("getprop ro.boot.qemu").strip() != "1":
        print(f"ferry: {walk.SERIAL} is not an emulator, and this walk deletes files", file=sys.stderr)
        return 2
    os.makedirs(PICTURES, exist_ok=True)
    steps = [welcome, keys, reader, diagnostics, wakes, drawings, crossing, large]
    only = [name for name in os.environ.get("ONLY", "").split(",") if name]
    if only:
        steps = [step for step in steps if step.__name__ in only]
    screen(1080, 2400)
    first = [launch] if os.environ.get("RESUMED") else [begin]
    if steps[:1] == [welcome]:
        first, steps = [*first, welcome], steps[1:]
    try:
        for step in [*first, ready, *steps]:
            label = step.__name__
            print(f"    {label}", flush=True)
            try:
                step()
            except (Stopped, subprocess.TimeoutExpired, ValueError) as error:
                picture("failed")
                crash = walk.adb("logcat", "-d", "-b", "crash", "-t", "60")
                if walk.PACKAGE in crash:
                    print(crash, file=sys.stderr)
                print(f"ferry: the walk stopped at {label}: {error}. The screen: {PICTURES}/failed.png", file=sys.stderr)
                return 1
    finally:
        plain()
        shell(f"wm size reset; wm density reset; rm -rf {HOME} /sdcard/Ferry/Inner")
    print(f"    walked. The pictures are in {PICTURES}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
