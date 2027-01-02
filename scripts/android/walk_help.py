#!/usr/bin/env python3
"""Help (SPEC §22.5): every page opens, the search finds words, and links lead to pages and screens and back.

    [ONLY=<step>,...] walk_help.py SERIAL APK PACKAGE FAILED.png PICTURES

A fresh install in an emulator, and nothing else: no files, no server, no account. What the pages say is held to the
app by the unit tests; this looks at them as a person does, also dark, with the largest text, on its side and on a
tablet. The helpers are walk.py's. It uninstalls PACKAGE first, and puts the emulator's screen back as it was.
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
import time
from pathlib import Path

import walk
from walk import Stopped, go_back, nodes, press, reach, see, shell, tap, wait, words

PICTURES = sys.argv[5]
ROOT = Path(__file__).resolve().parents[2]
PHONE = "wm size 1080x2400; wm density 420"  # as a phone, also on an emulator of a foldable
PAGES = ROOT / "android/app/src/main/assets/help"


def title(page: str) -> str:
    return (PAGES / f"{page}.md").read_text(encoding="utf-8").splitlines()[0].removeprefix("# ")


def picture(name: str) -> None:
    time.sleep(1)
    shot = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap", "-p"], capture_output=True)
    with open(os.path.join(PICTURES, f"{name}.png"), "wb") as file:
        file.write(shot.stdout)


def plain() -> None:
    """A phone upright, in the light, with text of the usual size."""
    shell(f"{PHONE}; cmd uimode night no; settings put system font_scale 1.0")
    shell("settings put system accelerometer_rotation 0; settings put system user_rotation 0")
    time.sleep(3)


def is_there(text: str) -> bool:
    return any(words(n) == text for n in nodes())


def gone(text: str) -> None:
    wait(f"“{text}” to be gone", lambda: not is_there(text))


def link(text: str) -> None:
    """Presses a link at the end of a paragraph. A dump of the screen has the paragraph and not the links in it, so this
    presses the paragraph's last line, a little in from the left: right for the two links below on a phone."""
    paragraph = wait(f"a paragraph with “{text}”", lambda: [n for n in nodes() if text in (n.get("text") or "")])[0]
    left, _, _, bottom = map(int, re.findall(r"\d+", paragraph.get("bounds", "")))
    shell(f"input tap {left + 200} {bottom - 30}")
    time.sleep(1)


def open_help() -> None:
    walk.tab("Settings")
    reach("Help")
    see("Search Help")


def begin() -> None:
    plain()
    walk.fresh_install()


def every_page() -> None:
    open_help()
    picture("01-help")
    # In the order of the list, so that it is scrolled through once.
    for page in order():
        reach(title(page))
        see(summary(page))
        go_back()
        see("Search Help")


def order() -> list[str]:
    source = (ROOT / "android/app/src/main/kotlin/com/roadwaffle/ferry/ui/help/HelpBook.kt").read_text(encoding="utf-8")
    listed = [line.split('"')[1] for line in source.splitlines() if "R.drawable.ic_" in line and '("' in line]
    if len(listed) != len(list(PAGES.glob("*.md"))):
        raise Stopped(f"the list of pages was not understood: {listed}")
    return listed


def summary(page: str) -> str:
    return (PAGES / f"{page}.md").read_text(encoding="utf-8").splitlines()[2].strip("*")


def search() -> None:
    if not is_there("Search Help"):
        open_help()
    for _ in range(4):
        shell("input swipe 540 900 540 2000 200")
    tap("Search Help")
    walk.typed("fingerprint")
    see(title("app-lock"))
    picture("02-found")
    shell("input keyevent KEYCODE_ENTER")  # puts the keyboard away
    tap(title("vaults"))
    # It opens at the words and not at the top, and the bar says which page it is.
    see("A fingerprint or your face")
    see(title("vaults"))
    picture("03-found-in-page")
    go_back()
    see("fingerprint")
    tap("Clear the Search")
    see(title("connections"))
    tap("Search Help")
    walk.typed("submarine")
    see("Nothing in Help matches “submarine”")
    shell("input keyevent KEYCODE_ENTER")
    tap("Clear the Search")


def links() -> None:
    """From a page to another, to a screen of Ferry, and back to where one was."""
    if not is_there("Search Help"):  # when this step is taken alone
        open_help()
    tap(title("connections"))
    link("Open Add Location")
    see("Windows or NAS Share (SMB)")
    go_back()
    link("Files on this phone")
    see(title("phone"))
    see(summary("phone"))
    go_back()
    see(summary("connections"))
    go_back()
    see("Search Help")


def from_a_screen() -> None:
    """A screen's own link opens its page over it, at the right part, and Back leads to it again."""
    walk.locations()
    tap("Add Location")
    reach("WebDAV or Nextcloud")
    reach("Learn More in Help")
    see("WebDAV and Nextcloud")
    picture("04-from-a-form")
    reach("All Help Pages")
    see("Search Help")
    go_back()
    go_back()
    see("Test Connection")
    go_back()
    go_back()
    walk.tab("Syncs")
    tap("How a sync works")
    see(summary("sync"))
    go_back()
    see("No syncs yet")


def every_look() -> None:
    open_help()
    shell("cmd uimode night yes")
    picture("05-dark")
    reach(title("connections"))
    shell("input swipe 540 1900 540 500 300")
    picture("06-dark-page")
    shell("cmd uimode night no; settings put system font_scale 2.0")
    time.sleep(3)
    picture("07-largest-text")
    shell("settings put system font_scale 1.0; settings put system user_rotation 1")
    time.sleep(3)
    picture("08-on-its-side")
    shell("settings put system user_rotation 0")
    go_back()


def wide() -> None:
    open_help()
    shell("wm size 2560x1600; wm density 320")
    time.sleep(4)
    picture("09-tablet")
    if not is_there("Search Help"):
        raise Stopped("Help did not stay when the window grew")
    tap(title("browse"))
    see(summary("browse"))
    shell("input swipe 1280 1200 1280 300 300")
    picture("10-tablet-page")
    tap("Back")
    see("Search Help")
    # In a card a tap beside it closes it, and what was under it is there.
    tap("Close")
    gone("Search Help")


def main() -> int:
    if shell("getprop ro.boot.qemu").strip() != "1":
        print(f"ferry: {walk.SERIAL} is not an emulator, and this walk uninstalls Ferry", file=sys.stderr)
        return 2
    os.makedirs(PICTURES, exist_ok=True)
    try:
        steps = [every_page, search, links, from_a_screen, every_look, wide]
        only = [name for name in os.environ.get("ONLY", "").split(",") if name]
        for step in [begin, *(s for s in steps if not only or s.__name__ in only)]:
            name = step.__name__.replace("_", " ")
            print(f"    {name}", flush=True)
            try:
                step()
            except (Stopped, subprocess.TimeoutExpired, ValueError) as error:
                picture("failed")
                crash = walk.adb("logcat", "-d", "-b", "crash", "-t", "60")
                if walk.PACKAGE in crash:
                    print(crash, file=sys.stderr)
                print(f"ferry: the walk of Help stopped at {name}: {error}. The screen: {PICTURES}/failed.png", file=sys.stderr)
                return 1
    finally:
        plain()
        shell("wm size reset; wm density reset")
    print(f"    walked. The pictures are in {PICTURES}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
