#!/usr/bin/env python3
"""Syncing from where one is, and looking before and after (SPEC §16.2).

    walk_syncs.py SERIAL APK PACKAGE FAILED.png PICTURES

One tap in a folder's menu, taking it back, the question when two folders are different, Preview Changes at any time,
a run file by file, a folder left out for a while, and the menu of a sync's row. All of it on the phone alone, but
for the last step, which needs `make stores-up`. The helpers are walk.py's. It uninstalls PACKAGE first.
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
import time

import walk
from walk import Stopped, nodes, press, reach, see, shell, tap, wait, words

PICTURES = sys.argv[5]
HOME = "/sdcard/Ferry/Work"
# Where one tap puts them: at the top of the phone, under names nobody else has.
MADE = ("WalkPhotos", "WalkNotes")


def picture(name: str) -> None:
    shot = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap", "-p"], capture_output=True)
    with open(os.path.join(PICTURES, f"{name}.png"), "wb") as file:
        file.write(shot.stdout)


def content(path: str) -> str:
    return shell(f"cat '{path}' 2>/dev/null").strip()


def gone(text: str) -> None:
    wait(f"“{text}” to go", lambda: (shown := nodes()) and not any(words(n) == text for n in shown))


def browse(*parts: str) -> None:
    walk.tab("Browse")
    for _ in range(8):
        if any(words(n) == "This Phone" for n in nodes()):
            break
        walk.go_back()
    for part in parts:
        reach(part)


def row_menu(row: str, entry: str) -> None:
    """A long press on a row of the list of syncs."""
    left, top, right, bottom = map(int, re.findall(r"\d+", see(row).get("bounds")))
    x, y = (left + right) // 2, (top + bottom) // 2
    shell(f"input swipe {x} {y} {x} {y} 900")
    tap(entry)


def begin() -> None:
    paths = " ".join(["/sdcard/Ferry/Work", *(f"/sdcard/{name}" for name in MADE)])
    wait("the files of the last walk to go", lambda: shell(f"rm -rf {paths}; ls -d {paths} 2>/dev/null").strip() == "")
    walk.fresh_install()
    shell(f"mkdir -p {HOME}/WalkPhotos {HOME}/WalkNotes; echo one >{HOME}/WalkPhotos/a.txt; echo stays >{HOME}/WalkPhotos/keep.txt; echo here >{HOME}/WalkNotes/n.txt")
    walk.allow_files()


def nowhere_yet() -> None:
    """Before there is a place to sync to, New Sync asks; Settings chooses one."""
    browse("This Phone", "Ferry", "Work")
    walk.button_of("WalkPhotos", "More")
    see("Sync This Folder…")
    walk.go_back()
    walk.tab("Settings")
    reach("One-Tap Sync")
    see("Nowhere yet: the first sync you make sets it")
    tap("This Phone")
    picture("01-where")


def taken_back() -> None:
    browse("This Phone", "Ferry", "Work")
    walk.button_of("WalkPhotos", "More")
    picture("02-menu")
    tap("Sync to This Phone")
    see("Syncing WalkPhotos to This Phone › WalkPhotos")
    picture("03-notice")
    tap("Cancel")
    # The notice stands for five seconds, which a busy computer can miss. That the sync is gone does not pass.
    walk.button_of("WalkPhotos", "More")
    see("Sync to This Phone")
    if any(words(n) == "Sync Now" for n in nodes()):
        raise Stopped("the sync is still there")
    walk.go_back()
    if content(f"{HOME}/WalkPhotos/a.txt") != "one":
        raise Stopped("the file is not where it was")


def one_tap() -> None:
    walk.button_of("WalkPhotos", "More")
    tap("Sync to This Phone")
    see("Syncing WalkPhotos to This Phone › WalkPhotos")
    wait("the copy", lambda: content("/sdcard/WalkPhotos/a.txt") == "one")
    # The folder is a sync's now, and its menu runs it.
    walk.button_of("WalkPhotos", "More")
    see("Sync Now")
    see("Up to date", part=True)
    see("Sync to Another Folder…")
    walk.go_back()


def asks() -> None:
    """Another file under the same name: nothing is changed, and the question comes by itself."""
    shell("mkdir -p /sdcard/WalkNotes; echo something else altogether >/sdcard/WalkNotes/n.txt")
    walk.button_of("WalkNotes", "More")
    tap("Sync to This Phone")
    see("Review Changes")
    see("Approve and Sync")
    picture("04-asks")
    if content(f"{HOME}/WalkNotes/n.txt") != "here" or content("/sdcard/WalkNotes/n.txt") != "something else altogether":
        raise Stopped("a file was changed before anyone agreed")
    tap("Don’t Run")


def preview() -> None:
    """What a run would do, without it; and then that, from the same screen."""
    walk.tab("Syncs")
    # The automatic run must not come first.
    tap("WalkPhotos")
    reach("When a file changes on this phone")
    time.sleep(1)
    shell(f"echo two >{HOME}/WalkPhotos/b.txt; rm /sdcard/WalkPhotos/a.txt")
    for _ in range(3):
        shell("input swipe 540 900 540 2000 300")
    tap("Preview Changes")
    see("Nothing has been changed. This is what a run would do now.")
    see("b.txt")
    see("a.txt")
    picture("05-preview")
    if content("/sdcard/WalkPhotos/b.txt"):
        raise Stopped("the preview copied a file")
    tap("Sync Now")
    wait("the new file in the other folder", lambda: content("/sdcard/WalkPhotos/b.txt") == "two")
    # The screen stays, with what the run did.
    see("No changes. Both folders are already the same here.", part=True)
    walk.go_back()
    see("Up to date", part=True)


def run_detail() -> None:
    """The newest line of the history, file by file, from the menu of the sync's row."""
    walk.tab("Syncs")
    row_menu("WalkPhotos", "History")
    see("1 to trash", part=True)
    picture("06-history")
    press(min((n for n in nodes() if "1 to trash" in words(n)), key=lambda n: int(re.findall(r"\d+", n.get("bounds"))[1])))
    see("What it did")
    see("1 file moved to trash")
    see("Started by hand", part=True)
    reach("b.txt")
    picture("07-run")
    reach("Failed")
    see("None.")
    walk.go_back()


def conflicts() -> None:
    """Two files emptied in one folder: each asks, is looked at closely, and becomes what is chosen."""
    other = "/sdcard/WalkPhotos"
    lines = "; ".join(f"echo line {n}" for n in range(1, 13))
    shell(f"({lines}) >{HOME}/WalkPhotos/lines.txt")
    walk.tab("Syncs")
    reach("WalkPhotos")
    walk.sync_now()
    wait("the lines in both folders", lambda: content(f"{other}/lines.txt").endswith("line 12"))
    shell(f": >{HOME}/WalkPhotos/lines.txt; : >{HOME}/WalkPhotos/keep.txt")
    walk.sync_now()
    see("2 conflicts", part=True)
    walk.tab("Syncs")
    tap("2 conflicts to resolve")
    see("Compare the Two Versions")
    picture("12-conflicts")
    reach("lines.txt")  # the nearest “Compare” is the first one's, whichever that is
    tap("Compare the Two Versions")
    see("Conflict")
    see("What to Keep")
    picture("13-conflict")
    for _ in range(4):
        shell("input swipe 540 1700 540 900 300")
    see("Line by Line")
    picture("14-line-by-line")
    try:
        shell("wm size 2400x1800; wm density 320; cmd uimode night yes")
        time.sleep(4)
        for _ in range(4):
            shell("input swipe 1700 600 1700 1500 300")
        picture("14-wide-and-dark")
        shell("wm size reset; wm density reset; cmd uimode night no; settings put system font_scale 2.0")
        time.sleep(4)
        picture("14-largest")
    finally:
        shell("wm size reset; wm density reset; cmd uimode night no; settings put system font_scale 1.0")
    time.sleep(4)
    if content(f"{other}/keep.txt") != "stays" or not content(f"{other}/lines.txt"):
        raise Stopped("a version was replaced before anybody answered")
    for _ in range(5):
        shell("input swipe 540 900 540 2000 300")
    keep = "Keep the Version in This Phone › WalkPhotos"
    reach(keep)
    full = lambda: [name for name in ("keep.txt", "lines.txt") if content(f"{HOME}/WalkPhotos/{name}")]
    wait("the full version in both folders", lambda: len(full()) == 1)
    see("Conflicts")
    reach("Keep Both")
    see("Nothing to resolve")
    see("Kept both", part=True)
    picture("15-resolved")
    kept = [name for name in shell(f"ls '{other}'").splitlines() if "(conflict" in name]
    if len(kept) != 1 or not content(f"{other}/{kept[0]}"):
        raise Stopped(f"Keep Both did not leave both: {kept}")
    walk.go_back()
    tap("WalkPhotos")
    reach("Trash")
    see("was in This Phone", part=True)
    picture("16-trash")
    walk.go_back()


def problems() -> None:
    """A file that cannot be used is told of over every sync, with why, and the way to its folder."""
    inner = f"{HOME}/WalkPhotos/Inner"
    shell(f"mkdir -p {inner}; echo x >{inner}/inside.txt; head -c 1 /dev/zero >{inner}/.syncignore")
    walk.tab("Syncs")
    tap("WalkPhotos")
    walk.sync_now()
    time.sleep(5)
    walk.tab("Syncs")
    tap("1 file Ferry could not copy")
    see("first seen", part=True)
    picture("17-problems")
    tap("Show the folder of .syncignore")
    see("inside.txt")
    shell(f"rm -r {inner}")
    for _ in range(3):
        walk.go_back()


def paused() -> None:
    """Left out, a folder gets nothing; taken back in, it gets what it missed."""
    walk.tab("Syncs")
    tap("WalkPhotos")
    walk.button_of("This Phone › WalkPhotos", "More")
    tap("Pause This Folder")
    see("Paused")
    picture("08-paused")
    shell(f"echo three >{HOME}/WalkPhotos/c.txt")
    walk.sync_now()
    time.sleep(6)
    if content("/sdcard/WalkPhotos/c.txt"):
        raise Stopped("a paused folder was written to")
    walk.button_of("This Phone › WalkPhotos", "More")
    tap("Resume")
    gone("Paused")
    walk.sync_now()
    wait("what it missed", lambda: content("/sdcard/WalkPhotos/c.txt") == "three")


def row() -> None:
    walk.tab("Syncs")
    row_menu("WalkNotes", "Rename…")
    see("Rename Sync")
    shell("input keyevent MOVE_END" + " DEL" * 12)
    walk.typed("Letters")
    tap("Rename")
    row_menu("Letters", "Remove Sync…")
    see("Remove “Letters”?")
    picture("09-remove")
    tap("Remove Sync")
    gone("Letters")
    if content(f"{HOME}/WalkNotes/n.txt") != "here":
        raise Stopped("removing a sync touched its files")


def options() -> None:
    """What decides when it starts, what it leaves alone, and a folder more."""
    walk.tab("Syncs")
    reach("WalkPhotos")
    reach("How It Syncs")
    see("This Sync Has Its Own Conditions")
    if not any(words(n) == "On These Networks" for n in nodes()):
        tap("This Sync Has Its Own Conditions")
    reach("On These Networks")
    tap("Add a Network by Name…")
    shell("input text Harbor")
    # The button, not the name in the field.
    tap("Add")
    wait("the dialog to go", lambda: (now := nodes()) and not any(words(n) == "Cancel" for n in now))
    see("Harbor")
    picture("10-networks")
    walk.go_back()
    see("Harbor")
    reach("With Tailscale connected")
    reach("Skip Large Files")
    press(see("Larger than 10 MB", part=True))
    see("Larger than 10 MB", part=True)
    shell("input swipe 540 1700 540 700 400")  # at the edge of the screen a tap is the system's
    time.sleep(1)
    reach("Ask Before Removing Many Files")
    tap("More than 25% of a folder, and more than 10 files")
    see("More than 25% of a folder, and more than 10 files")
    picture("11-options")
    walk.go_back()
    see("WalkPhotos")


def from_server() -> None:
    """A folder on a server comes down to Ferry's own."""
    walk.server("true")
    walk.tab("Browse")
    # It is still in the folder that was synced last.
    for _ in range(6):
        if any(words(n) == "Add Location" for n in nodes()):
            break
        walk.go_back()
    walk.add_server()
    walk.browse_server()
    press(walk.top_button("More"))
    tap("Sync to This Phone › Ferry")
    wait("the files from the server", lambda: content(f"{walk.PHONE}/server.txt") == "from-the-server")
    walk.server(f"rm -rf {walk.SHARE}")
    shell(f"rm -rf {walk.PHONE}")


def main() -> int:
    if shell("getprop ro.boot.qemu").strip() != "1":
        print(f"ferry: {walk.SERIAL} is not an emulator, and this walk deletes files", file=sys.stderr)
        return 2
    os.makedirs(PICTURES, exist_ok=True)
    steps = [nowhere_yet, taken_back, one_tap, asks, preview, run_detail, conflicts, problems, paused, row, options, from_server]
    only = [name for name in os.environ.get("ONLY", "").split(",") if name]
    if only:
        steps = [step for step in steps if step.__name__ in only]
    for step in [*([] if os.environ.get("RESUMED") else [begin]), *steps]:
        name = step.__name__.replace("_", " ")
        print(f"    {name}", flush=True)
        try:
            step()
        except (Stopped, subprocess.TimeoutExpired, ValueError) as error:
            picture("failed")
            crash = walk.adb("logcat", "-d", "-b", "crash", "-t", "60")
            if walk.PACKAGE in crash:
                print(crash, file=sys.stderr)
            print(f"ferry: the walk of the syncs stopped at {name}: {error}. The screen: {PICTURES}/failed.png", file=sys.stderr)
            return 1
    shell("rm -rf " + " ".join(f"/sdcard/{name}" for name in MADE))
    print(f"    walked. The pictures are in {PICTURES}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
