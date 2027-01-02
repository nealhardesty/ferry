#!/usr/bin/env python3
"""More work with files (SPEC §9, §16.2, §17.1): names that are taken, Paste, Search, a swipe on a row, Favorites and
Recent Folders, where something goes, what another app shares, and Transfers.

    walk_files_more.py SERIAL APK PACKAGE FAILED.png PICTURES

A fresh install in an emulator, with files made here on the phone alone: no server and no account. What Ferry says it
did is looked up on the phone. The helpers are walk.py's. It uninstalls PACKAGE first. ONLY=names,paste does the
beginning and then those steps; RESUMED=1 goes on with the Ferry that is there.
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
import time

import walk
from walk import Stopped, go_back, launch, nodes, press, reach, see, shell, tap, wait, words

PICTURES = sys.argv[5]
WORK = "/sdcard/Ferry/Harbor"


def picture(name: str) -> None:
    shot = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap", "-p"], capture_output=True)
    with open(os.path.join(PICTURES, f"{name}.png"), "wb") as file:
        file.write(shot.stdout)


def there(name: str) -> bool:
    return shell(f"ls -d '{WORK}/{name}' 2>/dev/null").strip() != ""


def shown(text: str, part: bool = False) -> bool:
    return any(text in words(n) if part else words(n) == text for n in nodes())


def gone(text: str) -> None:
    wait(f"“{text}” to go", lambda: (now := nodes()) and not any(words(n) == text for n in now))


def hold(text: str) -> None:
    left, top, right, bottom = map(int, re.findall(r"\d+", see(text).get("bounds", "")))
    x, y = (left + right) // 2, (top + bottom) // 2
    shell(f"input swipe {x} {y} {x} {y} 900")


def begin() -> None:
    wait("the files of the last walk to go", lambda: not shell(f"rm -rf {WORK}; ls -d {WORK} 2>/dev/null").strip())
    walk.fresh_install()
    shell(
        f"mkdir -p {WORK}/Letters/Old {WORK}/Target; cd {WORK}; echo one >letter.txt; echo two >Letters/second-letter.txt; "
        "echo three >Letters/Old/third-letter.txt; echo old >Target/letter.txt; echo hidden >.letter-hidden.txt"
    )
    walk.allow_files()
    work()


def work() -> None:
    """The folder of this walk, from wherever Ferry is."""
    launch()
    walk.locations()
    for part in ("This Phone", "Ferry", "Harbor"):
        reach(part)
    see("letter.txt")


def folder_menu(entry: str) -> None:
    press(walk.top_button("More"))
    reach(entry)


def field():
    return wait("the field", lambda: [n for n in nodes() if "EditText" in n.get("class", "")])[0]


def write(text: str) -> None:
    press(field())
    shell("input keyevent MOVE_END" + " DEL" * 40)
    walk.typed(text)


def names() -> None:
    """A free name is there already, one that is taken is refused while it is typed, and only the stem is marked."""
    walk.press(walk.top_button("New Folder"))
    if field().get("text") != "New Folder":
        raise Stopped(f"the name that is suggested is “{field().get('text')}”")
    write("Letters")
    see("That name is already taken here.")
    picture("01-name-taken")
    write("Fresh")
    gone("That name is already taken here.")
    shell("input keyevent ENTER")
    wait("the new folder", lambda: there("Fresh"))
    walk.button_of("letter.txt", "More")
    reach("Rename")
    shell("input text note")
    shell("input keyevent ENTER")
    wait("the new name, with its ending", lambda: there("note.txt"))
    walk.button_of("note.txt", "More")
    reach("Rename")
    write("letter.txt")
    shell("input keyevent ENTER")
    wait("the old name", lambda: there("letter.txt"))


def paste() -> None:
    """Words on the clipboard become a file, and a second time another one."""
    see("letter.txt")
    walk.button_of("letter.txt", "More")
    reach("Get Info")
    see("Other apps can open it too.", part=True)
    picture("02-info")
    reach("Copy Path")
    go_back()
    folder_menu("Paste")
    wait("the pasted file", lambda: "letter.txt" in shell(f"cat '{WORK}/Pasted Text.txt' 2>/dev/null"))
    see("Pasted Text.txt")
    folder_menu("Paste")
    wait("the second one", lambda: there("Pasted Text 2.txt"))
    press(walk.top_button("More"))
    for entry in ("Paste", "Add from Files…", "Add from Photos…"):
        see(entry)
    picture("03-folder-menu")
    go_back()


def search() -> None:
    """In this folder or everywhere, how many, and what was found can be worked with where it stands."""
    tap("Letters")
    see("second-letter.txt")
    press(walk.top_button("Search"))
    walk.typed("letter")
    see("2 results")
    picture("04-search")
    tap("This Phone")
    wait("more of them", lambda: shown("letter.txt"))
    tap("This Folder")
    see("2 results")
    walk.button_of("third-letter.txt", "More")
    see("Rename")
    tap("Show in Folder")
    see("third-letter.txt")
    if shown("second-letter.txt"):
        raise Stopped("Show in Folder did not go to the folder it is in")
    work()


def size() -> tuple[int, int]:
    wide, high = map(int, re.findall(r"(\d+)x(\d+)", shell("wm size"))[-1])
    return wide, high


def swipe_row(name: str, left: bool) -> None:
    at = list(map(int, re.findall(r"\d+", see(name).get("bounds", ""))))
    y, wide = (at[1] + at[3]) // 2, size()[0]
    begins, ends = (wide * 7 // 10, wide * 2 // 10) if left else (wide * 3 // 10, wide * 8 // 10)
    shell(f"input swipe {begins} {y} {ends} {y} 250")
    time.sleep(1)


def swipes() -> None:
    """A swipe brings out what can be done and does nothing by itself; Delete still asks."""
    swipe_row("letter.txt", left=True)
    see("Move")
    picture("05-swipe")
    tap("Delete")
    see("Delete “letter.txt”?")
    tap("Cancel")
    if not there("letter.txt"):
        raise Stopped("a swipe deleted a file before anybody answered")
    swipe_row("letter.txt", left=False)
    tap("Rename")
    if field().get("text") != "letter.txt":
        raise Stopped("the swipe does not rename the row it was on")
    tap("Cancel")
    swipe_row("Letters", left=True)
    see("Move")
    swipe_row("letter.txt", left=True)
    if len([n for n in nodes() if words(n) == "Move"]) != 1:
        raise Stopped("two rows stand open")
    go_back()
    gone("Move")
    if not shown("letter.txt"):
        raise Stopped("Back left the folder instead of closing the row")
    work()


def favorites() -> None:
    """The folder itself becomes one; the list of places puts them in order and lets them go."""
    folder_menu("Add to Favorites")
    walk.button_of("Target", "More")
    reach("Add to Favorites")
    time.sleep(1)
    walk.locations()
    see("Target")
    top = lambda name: int(re.findall(r"\d+", see(name).get("bounds", ""))[1])
    if top("Harbor") > top("Target"):
        raise Stopped("the one that was added first does not stand first")
    walk.button_of("Target", "More")
    tap("Move Up")
    wait("the other order", lambda: top("Target") < top("Harbor"))
    picture("06-home")
    walk.button_of("Target", "More")
    tap("Remove from Favorites")
    time.sleep(1)
    reach("Recent Folders")
    picture("07-recent")
    work()
    folder_menu("Remove from Favorites")


def destination() -> None:
    """It opens where the file is, says why not there, and a move in a few taps arrives."""
    walk.button_of("Pasted Text.txt", "More")
    reach("Move To…")
    see("It is in this folder already.")
    picture("08-destination")
    tap("Fresh")
    gone("It is in this folder already.")
    tap("Move Here")
    wait("the file in the other folder", lambda: there("Fresh/Pasted Text.txt") and not there("Pasted Text.txt"))


def transfers() -> None:
    """A question that can wait, asked again from the list, where one that is over can be looked at and taken out."""
    see("letter.txt")
    walk.button_of("letter.txt", "More")
    reach("Copy To…")
    see("Copy Here")
    tap("Target")
    see("letter.txt")
    tap("Copy Here")
    see("“letter.txt” is already there")
    picture("09-clash")
    tap("Later")
    time.sleep(1)
    picture("10-strip")
    folder_menu("Transfers")
    see("Needs an answer", part=True)
    picture("11-transfers")
    tap("Answer…")
    tap("Keep Both")
    wait("both files", lambda: len(shell(f"ls {WORK}/Target").split("\n")) >= 3)
    if shell(f"cat {WORK}/Target/letter.txt").strip() != "old":
        raise Stopped("a file was replaced though both were to be kept")
    see("Finished")
    press(wait("the copy", lambda: [n for n in nodes() if "Copied" in words(n)])[0])
    see("Status")
    picture("12-transfer")
    go_back()
    hold("Copied letter.txt")
    tap("Remove from List")
    gone("Copied letter.txt")
    picture("13-transfers-after")
    work()


def share(text: str) -> None:
    shell(
        f"am start -a android.intent.action.SEND -t text/plain --es android.intent.extra.TEXT '{text}' "
        f"-n {walk.PACKAGE}/com.roadwaffle.ferry.MainActivity"
    )
    wait("the question where it goes", lambda: shown("Save 1 file to…") or shown("Save Here"))


def shared() -> None:
    """What another app gives is kept until somebody says where it goes, also when Ferry is closed meanwhile."""
    share("first words")
    picture("14-shared")
    go_back()
    see("Keep this for later?")
    picture("15-keep")
    tap("Later")
    walk.locations()
    see("1 shared item")
    picture("16-waits")
    shell(f"am force-stop {walk.PACKAGE}")
    launch()
    see("Save 1 file to…")
    for part in ("This Phone", "Ferry", "Harbor", "Fresh"):
        reach(part)
    tap("Save Here")
    wait("the shared words", lambda: "first words" in shell(f"cat {WORK}/Fresh/Shared*.txt 2>/dev/null"))
    share("second words")
    see("Save Here")
    if not shown("Fresh"):
        raise Stopped("it does not open in the folder the last one went to")
    go_back()
    if not shown("Keep this for later?"):
        tap("Locations")
        go_back()
    tap("Discard")
    time.sleep(1)
    if "wait-" in shell(f"run-as {walk.PACKAGE} ls no_backup/inbox 2>/dev/null"):
        raise Stopped("what was discarded is still there")


def left_at() -> None:
    """Ferry opens in the folder it was left in, with the way back to everything."""
    work()
    tap("Letters")
    see("second-letter.txt")
    time.sleep(1)
    shell(f"am force-stop {walk.PACKAGE}")
    launch()
    see("second-letter.txt")
    go_back()
    see("letter.txt")
    walk.locations()


def main() -> int:
    if shell("getprop ro.boot.qemu").strip() != "1":
        print(f"ferry: {walk.SERIAL} is not an emulator, and this walk deletes files", file=sys.stderr)
        return 2
    os.makedirs(PICTURES, exist_ok=True)
    steps = [names, paste, search, swipes, favorites, destination, transfers, shared, left_at]
    only = [name for name in os.environ.get("ONLY", "").split(",") if name]
    if only:
        steps = [step for step in steps if step.__name__ in only]
    for step in [work if os.environ.get("RESUMED") else begin, *steps]:
        print(f"    {step.__name__.replace('_', ' ')}", flush=True)
        try:
            step()
        except (Stopped, subprocess.SubprocessError, ValueError) as error:
            picture("failed")
            crash = walk.adb("logcat", "-d", "-b", "crash", "-t", "60")
            if walk.PACKAGE in crash:
                print(crash, file=sys.stderr)
            print(f"ferry: the walk stopped at {step.__name__}: {error}. The screen: {PICTURES}/failed.png", file=sys.stderr)
            return 1
    print(f"    walked: Android {shell('getprop ro.build.version.release').strip()}. The pictures are in {PICTURES}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
