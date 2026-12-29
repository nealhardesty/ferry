#!/usr/bin/env python3
"""Ferry on an unfolded phone, and what folding, turning and resizing do to it (SPEC §16.1).

    walk_wide.py SERIAL APK PACKAGE FAILED.png PICTURES

A fresh install in the folding emulator of foldable.sh, with made-up folders on the phone alone: no server
and no account. The sidebar and every row of it, and then the window changed in the middle of things. A
picture of each size, light and dark, is left in PICTURES. The helpers are walk.py's, which reads the same
first four arguments. It uninstalls PACKAGE first.
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
import time

import walk
from walk import Stopped, launch, nodes, press, see, shell, tap, typed, wait, words

PICTURES = sys.argv[5]
# Pixels and dots per inch. The first is about what a Galaxy Fold is when it is open.
INNER = ("1968x2184", 420)  # 750 by 832 dp
INNER_ACROSS = ("2184x1968", 420)  # 832 by 750
OUTER = ("1080x2520", 420)  # 411 by 960
TABLET = ("2560x1600", 320)  # 1280 by 800
SPLIT = ("984x2184", 420)  # half of the inner screen: 375 by 832
HOME = "/sdcard/Ferry"


def size(to: tuple[str, int]) -> None:
    shell(f"wm size {to[0]}; wm density {to[1]}")
    time.sleep(3)


def picture(name: str) -> None:
    time.sleep(1.5)
    shot = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap", "-p"], capture_output=True)
    with open(os.path.join(PICTURES, f"{name}.png"), "wb") as file:
        file.write(shot.stdout)


def box(node) -> list[int]:
    return list(map(int, re.findall(r"\d+", node.get("bounds", "0,0,0,0"))))


def shown(text: str, part: bool = False) -> bool:
    return any((text in words(n)) if part else (words(n) == text) for n in nodes())


def gone(text: str) -> None:
    wait(f"“{text}” to go", lambda: (lambda all_: all_ and not any(words(n) == text for n in all_))(nodes()))


def row(text: str) -> None:
    """A row of the sidebar: the leftmost of what has these words."""
    found = wait(f"“{text}” in the sidebar", lambda: [n for n in nodes() if words(n) == text])
    press(min(found, key=lambda n: box(n)[0]))


def beside(text: str) -> None:
    """The words are in what is beside the sidebar, not in it."""
    edge = box(see("Hide Sidebar"))[0] + 600

    wait(f"“{text}” beside the sidebar", lambda: [n for n in nodes() if words(n) == text and box(n)[0] > edge])


def beyond(text: str) -> None:
    """Taps the words in what is beside the sidebar, scrolling down to them."""
    for _ in range(12):
        found = [n for n in nodes() if words(n) == text and box(n)[0] > 700]
        if found:
            press(found[-1])
            return
        shell("input swipe 1500 1600 1500 900 400")
        time.sleep(1)
    raise Stopped(f"“{text}” is nowhere beside the sidebar")


def device() -> str:
    """What Ferry calls it: this emulator folds, but does not say that it has a hinge as a real one does."""
    return "This Phone" if "sensor.hinge_angle" in shell("pm list features") else "This Tablet"


def enter(*names: str) -> None:
    """Folders one in another, in what is beside the sidebar: the rightmost of what has the words."""
    for name in names:
        found = wait(f"“{name}”", lambda: [n for n in nodes() if words(n) == name])
        press(max(found, key=lambda n: box(n)[0]))


def begin() -> None:
    shell(f"rm -rf {HOME} /sdcard/.~probe*")  # an earlier walk's
    size(OUTER)
    walk.fresh_install()  # it looks for a phone's tabs
    size(INNER)
    see("Hide Sidebar")
    picture("01-first-launch")
    shell(f"mkdir -p {HOME}/Holiday/Photos/2026 {HOME}/Papers")
    shell(f"for i in $(seq -w 1 60); do echo made-up $i > {HOME}/Holiday/Photos/2026/note-$i.txt; done")
    shell(f"echo bread > {HOME}/Papers/recipe.txt; echo list > {HOME}/Papers/packing.md")
    row("Use this phone’s files")
    tap("Allow access to manage all files")
    time.sleep(1)
    shell("input keyevent BACK")
    see(device())
    wait("the folder Ferry tried the storage in to go", lambda: ".~probe" not in shell("ls -a /sdcard"))


def rows() -> None:
    row(device())
    beside("Ferry")
    enter("Ferry", "Holiday")
    see("Photos")
    row("Recents")
    beside("Recents")
    row("Syncs")
    beside("Syncs")
    if shown("Back"):
        raise Stopped("a row of the sidebar shows its screen with a Back button")
    row(device())
    beside("Ferry")


def closes() -> None:
    tap("Hide Sidebar")
    gone("Locations")
    shell(f"am force-stop {walk.PACKAGE}")
    launch()
    see("Show Sidebar")
    if shown("Locations"):
        raise Stopped("the sidebar opened again by itself")
    shell("input keycombination CTRL_LEFT ALT_LEFT S")
    see("Locations")


def deep() -> None:
    row(device())
    enter("Ferry", "Holiday", "Photos", "2026")
    see("note-01.txt")
    for _ in range(3):
        shell("input swipe 1500 1700 1500 700 400")
    time.sleep(1)


def folding() -> None:
    """A folder deep down, scrolled: the same row is at the top after each change."""
    deep()

    def first() -> str:
        names = [n for n in wait("the files", nodes) if words(n).startswith("note-")]
        if not names:
            raise Stopped("the folder is not there any more")
        return min(names, key=lambda n: box(n)[1]).get("text", "")

    before = first()
    picture("02-inner-portrait-deep")
    for name, to in (("outer", OUTER), ("inner", INNER), ("across", INNER_ACROSS), ("tablet", TABLET), ("split", SPLIT), ("inner again", INNER)):
        size(to)
        now = first()
        apart = abs(int(re.findall(r"\d+", now)[0]) - int(re.findall(r"\d+", before)[0]))
        if apart > 1:
            raise Stopped(f"{name}: {now} is at the top, and {before} was")


def a_form() -> None:
    """A half-filled form, through a fold."""
    tap("Add Location")
    tap("Windows or NAS Share (SMB)")
    walk.fill("Address", "nas.example")
    picture("03-form-card")
    size(OUTER)
    see("nas.example")
    picture("04-form-outer")
    size(INNER)
    see("nas.example")
    for _ in range(3):
        if shown("Holiday") or shown("note-", part=True):
            break
        shell("input keyevent BACK")
        time.sleep(1)
    see("note-", part=True)


def a_sync() -> None:
    """New Sync, from the sidebar, between two folders of the phone; its row in the sidebar runs it again."""
    row("New Sync")
    enter(device(), "Ferry", "Holiday")
    size(OUTER)  # in the middle of choosing
    see("Use This Folder")
    size(INNER)
    tap("Use This Folder")
    tap("A New Folder on This Phone")
    picture("05-new-sync")
    tap("Start Syncing")  # nothing is asked about the network
    wait("the copy", lambda: "note-60.txt" in shell(f"ls '{HOME}/Holiday 2/Photos/2026' 2>/dev/null"))
    see("Up to date")
    picture("06-sync")
    row(device())
    enter("Ferry")
    shell(f"echo later > {HOME}/Holiday/later.txt")
    tap("Sync Holiday now")  # the button in the sidebar
    wait("the later file in the copy", lambda: "later" in shell(f"cat '{HOME}/Holiday 2/later.txt' 2>/dev/null"))
    see("Papers")  # what is beside the sidebar stayed


def while_syncing() -> None:
    """A run that takes a while goes on through a fold, and its strip is there at every width."""
    # Made elsewhere and moved in at once: Ferry sees a file that changes, and would be done before the last.
    shell(f"mkdir -p {HOME}/New; for i in $(seq 1 4000); do echo $i > {HOME}/New/f$i.txt; done; mv {HOME}/New {HOME}/Holiday/Many")
    end = time.time() + walk.WAIT
    while not shown("Stop Holiday"):  # it may have begun by itself
        if time.time() > end:
            raise Stopped("the sync does not run")
        for button in [n for n in nodes() if words(n) == "Sync Holiday now"]:
            press(button)
    picture("06-syncing")
    size(OUTER)
    picture("06-syncing-outer")
    size(INNER)
    tap("Hide Sidebar")
    picture("06-syncing-closed")
    tap("Show Sidebar")
    many = lambda: shell(f"ls '{HOME}/Holiday 2/Many' | wc -l").strip()
    wait("all of the copies", lambda: many() == "4000")
    wait("the run to end", lambda: shown("Sync Holiday now"))


def after_a_launch() -> None:
    """Opened again where it was, and folded before anything is touched: still there."""
    row(device())
    enter("Ferry")
    shell(f"am force-stop {walk.PACKAGE}")
    launch()
    see("Papers")
    size(OUTER)
    see("Holiday")
    shell("input keyevent BACK")
    see(device())  # the folder above, and then the start of Browse with the tabs
    shell("input keyevent BACK")
    see("Settings")
    picture("06-outer-home")
    size(INNER)
    see("Hide Sidebar")


def a_favorite() -> None:
    """It is in the sidebar as soon as it is made one."""
    row(device())
    enter("Ferry")
    see("Papers")
    if not shown("Favorites") or shown("Long-press", part=True):
        walk.button_of("Papers", "More")
        tap("Add to Favorites")
    wait("the favorite in the sidebar", lambda: not shown("Long-press", part=True))
    row("Papers")
    see("recipe.txt")
    if shown("Back"):
        raise Stopped("a favorite shows its folder with a Back button")


def a_selection() -> None:
    """Rows that are selected stay so."""
    press(walk.top_button("More"))
    tap("Select")
    tap("recipe.txt")
    see("1 selected")
    size(OUTER)
    see("1 selected")
    size(INNER)
    see("1 selected")
    picture("07-selection")
    shell("input keyevent BACK")
    see("Search")


def a_file() -> None:
    """A file being shown covers the window, and stays through a fold."""
    tap("recipe.txt")
    see("bread", part=True)
    picture("08-viewer")
    size(OUTER)
    see("bread", part=True)
    size(INNER)
    see("bread", part=True)
    shell("input keyevent BACK")
    see("Hide Sidebar")


def settings() -> None:
    tap("Settings")
    see("Close")
    picture("09-settings")
    size(OUTER)
    picture("09-settings-outer")
    size(INNER)
    tap("Close")
    see("Hide Sidebar")


def hinge(angle: int) -> None:
    subprocess.run(["adb", "-s", walk.SERIAL, "emu", "sensor", "set", "hinge-angle0", str(angle)], capture_output=True)
    time.sleep(3)


def turn(to: int) -> None:
    shell(f"settings put system accelerometer_rotation 0; settings put system user_rotation {to}")
    time.sleep(3)


def half_open() -> None:
    """Like a book, the sidebar ends at the fold; like a laptop, a question and a card are clear of it."""
    shell("wm size reset; wm density reset")  # Android leaves the fold out when the size is not the screen's own
    turn(0)
    hinge(90)
    wide = int(re.findall(r"Physical size: (\d+)x", shell("wm size"))[0])
    place = box(see("New Folder"))
    if place[0] < wide // 2:
        raise Stopped("what is beside the sidebar begins before the fold")
    if max(box(n)[2] for n in nodes() if words(n) == "Recents") > wide // 2:
        raise Stopped("the sidebar goes over the fold")
    picture("12-half-open-book")
    turn(1)
    tap("New Folder")
    if box(see("Cancel"))[3] > wide // 2:
        raise Stopped("the question's buttons are at the fold or under it")
    picture("13-half-open-laptop")
    while not shown("Hide Sidebar"):
        shell("input keyevent BACK")
        time.sleep(1)
    turn(0)
    hinge(180)
    size(INNER)


def pictures() -> None:
    row(device())
    enter("Ferry")
    see("Papers")
    for name, to in (("inner-portrait", INNER), ("inner-landscape", INNER_ACROSS), ("outer", OUTER), ("tablet", TABLET)):
        size(to)
        for dress, night in (("light", "no"), ("dark", "yes")):
            shell(f"cmd uimode night {night}")
            picture(f"10-{name}-{dress}")
    shell("cmd uimode night no; settings put system font_scale 2.0")
    for name, to in (("inner-portrait", INNER), ("outer", OUTER)):
        size(to)
        picture(f"11-{name}-largest-text")
    shell("settings put system font_scale 1.0")
    size(INNER)


def main() -> int:
    if not walk.SERIAL.startswith("emulator-"):  # it wipes the storage's Ferry folder
        print(f"ferry: {walk.SERIAL} is not an emulator, and this walk deletes files", file=sys.stderr)
        return 2
    os.makedirs(PICTURES, exist_ok=True)
    steps = [begin, rows, closes, folding, a_form, a_sync, while_syncing, after_a_launch, a_favorite, a_selection, a_file, settings, half_open, pictures]
    if walk.RESUME[2]:
        steps = steps[steps.index(globals()[walk.RESUME[2]]) :]
    stopped = None
    for step in steps:
        print(f"    {step.__name__.replace('_', ' ')}", flush=True)
        try:
            step()
        except (Stopped, subprocess.TimeoutExpired, ValueError) as error:
            stopped = f"{step.__name__.replace('_', ' ')}: {error}"
            picture("failed")
            crash = walk.adb("logcat", "-d", "-b", "crash", "-t", "60")
            if walk.PACKAGE in crash:
                print(crash, file=sys.stderr)
            break
    if not os.environ.get("KEEP"):
        shell("wm size reset; wm density reset; cmd uimode night no; settings put system font_scale 1.0; settings put system user_rotation 0")
        hinge(180)
    if stopped:
        print(f"ferry: the wide walk stopped at {stopped}. The screen: {PICTURES}/failed.png", file=sys.stderr)
        return 1
    print(f"    walked. The pictures are in {PICTURES}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
