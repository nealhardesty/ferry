#!/usr/bin/env python3
"""What a sync leaves alone, what it waits for, and where its folders are (SPEC §6.9, §6.15, §10, §19.6).

    walk_syncs_more.py SERIAL APK PACKAGE FAILED.png PICTURES

A new sync with all its options, the preview in place, Don't Sync This with Undo and Remove Copies, a hidden folder
shown to other apps, New Vault and Add Existing Vault, Unlock and Sync. All of it on the phone alone. The helpers are
walk.py's. It uninstalls PACKAGE first.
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
TOP = "/sdcard/WalkMore"
PASSWORD = "walk-the-plank"


def picture(name: str) -> None:
    shot = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap", "-p"], capture_output=True)
    with open(os.path.join(PICTURES, f"{name}.png"), "wb") as file:
        file.write(shot.stdout)


def content(path: str) -> str:
    return shell(f"cat '{path}' 2>/dev/null").strip()


def there(path: str) -> bool:
    return shell(f"ls -d '{path}' 2>/dev/null").strip() == path


def browse(*parts: str) -> None:
    walk.locations()
    for part in parts:
        reach(part)


def up() -> None:
    for _ in range(4):
        shell("input swipe 540 900 540 2000 300")


def new_sync(first: str, *other: str) -> None:
    """New Sync from a folder of WalkMore, up to what is asked after the two folders."""
    browse("This Phone", "WalkMore")
    walk.button_of(first, "More")
    entry = wait("a way to a new sync", lambda: [n for n in nodes() if words(n) in ("Sync This Folder…", "Sync to Another Folder…")])
    press(entry[0])
    for part in other:
        reach(part)


def begin() -> None:
    gone = [TOP, "/sdcard/Ferry"]
    wait("the files of the last walk to go", lambda: shell(f"rm -rf {' '.join(gone)}; ls -d {' '.join(gone)} 2>/dev/null").strip() == "")
    walk.fresh_install()
    shell(f"mkdir -p {TOP}/Work/Films {TOP}/Letters; echo one >{TOP}/Work/a.txt; head -c 300000 /dev/zero >{TOP}/Work/Films/film.bin; echo dear >{TOP}/Letters/l.txt")
    walk.allow_files()


def options_first() -> None:
    """Everything a sync can be told is there before its first run, and a limit can be any number."""
    new_sync("Work", "Hidden from Other Apps")
    reach("All Options")
    reach("Skip Large Files")
    tap("Another Number…")
    shell("input keyevent MOVE_END DEL DEL DEL DEL")
    shell("input text 17")
    see("From 1 to 100000")
    picture("01-number")
    tap("Save")
    see("Larger than 17 MB", part=True)
    picture("02-options")
    tap("Start Syncing")
    see("Up to date", part=True)
    picture("03-sync")


def preview() -> None:
    walk.tab("Syncs")
    tap("Work")
    reach("When a file changes on this phone")
    time.sleep(1)
    shell(f"echo two >{TOP}/Work/b.txt; echo changed >{TOP}/Work/a.txt")
    up()
    tap("Preview Changes")
    see("b.txt", part=True)
    picture("04-preview")
    tap("Sync Now")
    see("Nothing to do here")
    picture("05-after")
    walk.go_back()
    see("Up to date", part=True)


def left_out() -> None:
    """Out, back with Undo, out again, and its copies removed once their number and size are read."""
    browse("This Phone", "WalkMore", "Work")
    mark = f"{TOP}/Work/Films/.syncignore"
    walk.button_of("Films", "More")
    tap("Don’t Sync This")
    see("“Films” is not synced now. The copies stay.")
    picture("06-left-out")
    tap("Undo")
    wait("the folder to sync again", lambda: not there(mark))
    walk.button_of("Films", "More")
    tap("Don’t Sync This")
    wait("the file that skips the folder", lambda: there(mark))
    walk.tab("Syncs")
    tap("Work")
    reach("Not Synced")
    see("Films")
    picture("07-not-synced")
    tap("Remove Copies…")
    press(see("Remove the Copies and Free", part=True))
    see("removed", part=True)
    picture("08-removed")
    tap("Done")
    if not there(f"{TOP}/Work/Films/film.bin"):
        raise Stopped("the original is gone")
    tap("Sync This Again")
    wait("the folder to sync again", lambda: not there(mark))
    walk.go_back()


def moved() -> None:
    """The hidden folder goes where other apps see it, with its files, and its sync goes on by itself."""
    walk.tab("Syncs")
    tap("Work")
    reach("Show to Other Apps")
    picture("09-move")
    tap("Move It")
    wait("the folder in the phone's storage", lambda: content("/sdcard/Ferry/Work/a.txt") == "changed")
    up()
    see("Up to date", part=True)
    picture("10-moved")
    if content(f"{TOP}/Work/a.txt") != "changed":
        raise Stopped("the first folder was changed")


def new_vault() -> None:
    walk.locations()
    tap("Add Location")
    reach("New Vault")
    walk.fill("Name", "WalkVault")
    walk.fill("Password", PASSWORD)
    picture("11-new-vault")
    walk.fill("Password again", PASSWORD)
    reach("Cipher")
    see("AES-CTR with HMAC")
    walk.go_back()
    reach("Create Vault")
    see("WalkVault is ready")
    picture("12-ready")
    reach("Open Vault")
    see("This folder is empty")


def locked_vault() -> None:
    new_sync("Letters", "WalkVault")
    tap("Start Syncing")
    see("Up to date", part=True)
    walk.locations()
    walk.button_of("WalkVault", "More")
    tap("Lock")
    see("Locked")
    shell(f"echo more >{TOP}/Letters/m.txt")


def unlock_and_sync() -> None:
    walk.tab("Syncs")
    see("Waiting for “WalkVault” to be unlocked", part=True)
    tap("Letters and WalkVault")
    up()
    picture("13-waits")
    tap("Unlock “WalkVault” and Sync")
    walk.fill("Password", PASSWORD)
    tap("Unlock")
    see("Up to date", part=True)
    picture("14-synced")
    browse("WalkVault")
    see("m.txt")


def vault_screen() -> None:
    walk.tab("Settings")
    reach("App Lock and Vaults")
    reach("WalkVault")
    see("Lock Now")
    picture("15-vault")
    tap("Lock Now")
    see("Locked")
    walk.go_back()


def existing_vault() -> None:
    """Out of Ferry and back in, found by its folder."""
    walk.tab("Syncs")
    left, top, right, bottom = map(int, re.findall(r"\d+", see("Letters and WalkVault").get("bounds")))
    shell(f"input swipe {(left + right) // 2} {(top + bottom) // 2} {(left + right) // 2} {(top + bottom) // 2} 900")
    tap("Remove Sync…")
    tap("Remove Sync")
    walk.locations()
    walk.button_of("WalkVault", "More")
    tap("Remove Vault…")
    tap("Remove Vault")
    tap("Add Location")
    reach("Add Existing Vault")
    tap("The Vault’s Folder")
    for part in ("This Phone", "Ferry", "WalkVault"):
        reach(part)
    reach("Use This Folder")
    see("A Cryptomator vault is here.")
    walk.fill("Password", "wrong-password")
    reach("Add and Unlock")
    see("That password does not open this vault.")
    picture("16-add-vault")
    walk.fill("Password", PASSWORD, clear=20)
    reach("Add and Unlock")
    see("m.txt")


def main() -> int:
    if shell("getprop ro.boot.qemu").strip() != "1":
        print(f"ferry: {walk.SERIAL} is not an emulator, and this walk deletes files", file=sys.stderr)
        return 2
    os.makedirs(PICTURES, exist_ok=True)
    steps = [options_first, preview, left_out, moved, new_vault, locked_vault, unlock_and_sync, vault_screen, existing_vault]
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
            print(f"ferry: the walk of more about syncs stopped at {name}: {error}. The screen: {PICTURES}/failed.png", file=sys.stderr)
            return 1
    shell(f"rm -rf {TOP} /sdcard/Ferry")
    print(f"    walked. The pictures are in {PICTURES}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
