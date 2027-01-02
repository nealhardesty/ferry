#!/usr/bin/env python3
"""Settings (SPEC §18): each one is changed on its screen, and what it is for is looked up where it acts.

    walk_settings.py SERIAL APK PACKAGE FAILED.png PICTURES

A fresh install in an emulator, with files made here on the phone alone: no server and no account. The helpers
are walk.py's. It uninstalls PACKAGE first.
"""

from __future__ import annotations

import os
import subprocess
import sys
import time

import walk
from walk import Stopped, go_back, nodes, press, reach, see, shell, tap, wait, words

PICTURES = sys.argv[5]
HOME = "/sdcard/Ferry/Set"


def picture(name: str) -> None:
    time.sleep(1)
    shot = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap", "-p"], capture_output=True)
    with open(os.path.join(PICTURES, f"{name}.png"), "wb") as file:
        file.write(shot.stdout)


def is_dark() -> bool:
    """Whether the screen is dark: most of its dots, read as the emulator has them."""
    raw = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap"], capture_output=True, timeout=60).stdout[16:]
    some = raw[40_000 :: 4004]  # one dot in a thousand, its red
    return sum(some) / len(some) < 110


def shown(text: str) -> bool:
    return any(words(n) == text for n in nodes())


def settings(row: str = "") -> None:
    """Settings from its top, and the screen behind a row of it."""
    walk.tab("Settings")
    for _ in range(3):
        shell("input swipe 540 700 540 2000 150")
    if row:
        reach(row)


def choose(row: str, answer: str) -> None:
    """One of the answers that a row asks for."""
    reach(row)
    see("Cancel")
    tap(answer, last=True)
    wait("the answer under its name", lambda: shown(answer) and not shown("Cancel"))


def is_on(row: str) -> bool:
    """Whether the switch a row is stands at on."""
    line = [n for n in nodes() if n.get("checkable") == "true" and row in [words(c) for c in n.iter("node")]]
    if not line:
        raise Stopped(f"“{row}” is no switch")
    return line[0].get("checked") == "true"


def folder() -> None:
    walk.locations()
    for name in ("This Phone", "Ferry", "Set"):
        reach(name)


def begin() -> None:
    shell(f"cmd uimode night no; rm -rf {HOME}")
    walk.fresh_install()
    shell(f"mkdir -p {HOME}/Inner; for i in $(seq 1 8); do echo $i >{HOME}/f$i.txt; done; echo h >{HOME}/.secret")
    walk.allow_files()


def whole() -> None:
    """Every row is there, in the order of iOS."""
    settings()
    picture("01-settings-top")
    for _ in range(2):
        shell("input swipe 540 1700 540 500 300")
    picture("02-settings-end")
    for row in ("Appearance", "App Lock and Vaults", "Files and Transfers", "Notifications", "Device name", "About Ferry"):
        see(row)


def name() -> None:
    """The device has a name from the start, and it is kept as it is typed."""
    settings("Device name")
    see("Save")
    picture("03-device-name")
    shell("input keyevent MOVE_END" + " DEL" * 60)
    walk.typed("Walker")
    tap("Save")
    see("Walker")


def dark() -> None:
    """Dark and light at once, whatever the phone is, and with the phone again after that."""
    settings("Appearance")
    picture("04-appearance")
    if is_dark():
        raise Stopped("it is dark before anybody asked")
    choose("Theme", "Dark")
    wait("the dark", is_dark)
    see("Appearance")  # the same screen as before
    picture("05-dark")
    shell(f"am force-stop {walk.PACKAGE}")
    walk.launch()
    see("Browse")
    wait("the dark after a launch", is_dark)
    settings("Appearance")
    choose("Theme", "Light")
    shell("cmd uimode night yes")
    time.sleep(3)
    wait("light in a dark phone", lambda: not is_dark())
    choose("Theme", "Follow the system")
    wait("dark with the phone", is_dark)
    shell("cmd uimode night no")
    wait("light with the phone", lambda: not is_dark())


def folders() -> None:
    """What a folder starts with."""
    folder()
    see(".secret")
    settings("Appearance")
    reach("Show hidden files")
    wait("the switch", lambda: not is_on("Show hidden files"))
    choose("Default view", "Icons")
    folder()
    see("f1.txt")
    if shown(".secret"):
        raise Stopped("a hidden file is shown")
    picture("06-icons-by-default")


def recents() -> None:
    """As many as is chosen; off, there are none, and Recents itself turns it on again."""
    folder()
    for number in range(1, 7):
        tap(f"f{number}.txt")
        see("Edit")
        go_back()
        see("f1.txt")
    files = lambda: [n for n in nodes() if words(n).startswith("f") and words(n).endswith(".txt")]
    walk.tab("Recents")
    wait("what was opened", lambda: len(files()) == 6)
    settings("Files and Transfers")
    choose("Files", "5")
    picture("07-files")
    walk.tab("Recents")
    wait("five of it", lambda: len(files()) == 5)
    settings("Files and Transfers")
    reach("Keep recents")
    wait("the switch", lambda: not is_on("Keep recents"))
    if shown("Folders"):
        raise Stopped("the rows under a switch that is off are still there")
    walk.tab("Recents")
    see("Recents are off")
    picture("08-recents-off")
    tap("Keep recents")
    see("f6.txt")  # what was noted before is not thrown away
    # Ferry goes on where it was left. Browse is Browse all the same, and not the way back to Recents or Syncs.
    for left in ("Recents", "Syncs"):
        walk.tab(left)
        time.sleep(1)
        shell(f"am force-stop {walk.PACKAGE}")
        walk.launch()
        see(left)
        time.sleep(2)
        if shown("Add Location"):
            raise Stopped(f"Ferry does not go on in {left}")
        walk.tab("Browse")
        see("Add Location")


def notifications() -> None:
    """Each kind has a switch. One that Android has closed says so, and leads there."""
    settings("Notifications")
    if int(shell("getprop ro.build.version.sdk")) >= 33:
        see("Off. Tap to allow.")
        picture("09-notifications-off")
        tap("Off. Tap to allow.")
        walk.tap_system("Allow")
    see("Tell me when")
    picture("10-notifications")
    wait("the switches", lambda: is_on("A Sync Failed"))
    if is_on("A Background Sync Finished"):
        raise Stopped("every quiet success is told from the start")
    tap("A Sync Failed")
    wait("the switch", lambda: not is_on("A Sync Failed"))
    tap("A Sync Failed")
    wait("the switch", lambda: is_on("A Sync Failed"))
    kinds = shell(f"dumpsys notification | grep -A400 'AppSettings: {walk.PACKAGE} ' | grep -o \"mId='[a-z.]*'\" | sort -u")
    for kind in ("overdue", "approval", "conflict", "failed", "vault", "finished"):
        if f"tell.{kind}" not in kinds:
            raise Stopped(f"Android has no channel for {kind}")


def channel() -> None:
    """What Android's own page closes is shown as off here, with the way back to that page."""
    settings("Notifications")
    reach("Sounds and more")
    time.sleep(2)
    picture("11-android-page")
    if shown("Show unused categories"):  # those that told nothing yet
        tap("Show unused categories")
        time.sleep(2)
    if shown("Other") and not shown("A Sync Failed"):  # a group that is folded, on later ones
        tap("Other")
    reach("A Sync Failed")
    time.sleep(2)
    # Its own page, which begins with the switch for it.
    switch = [n for n in nodes() if n.get("checkable") == "true"]
    if not switch or switch[0].get("checked") != "true":
        raise Stopped("Android's page of the kind has no switch that is on")
    press(switch[0])
    time.sleep(1)
    picture("12-android-channel")
    for _ in range(4):
        if shown("Tell me when"):
            break
        go_back()
    see("Off in Android’s settings. Tap to turn it on there.")
    picture("13-closed-in-android")


def sizes() -> None:
    """The same on its side, on a wide screen, and with the largest letters."""
    settings("Notifications")
    try:
        shell("settings put system font_scale 2.0")
        time.sleep(4)
        picture("14-largest-notifications")
        go_back()
        picture("15-largest")
        shell("settings put system font_scale 1.0; wm size 2400x1080")
        time.sleep(3)
        picture("16-on-its-side")
        shell("wm size 2400x1800; wm density 320")
        time.sleep(3)
        picture("17-wide")
    finally:
        shell("settings put system font_scale 1.0; wm size reset; wm density reset")
    time.sleep(3)
    settings("Appearance")
    see("Theme")


def main() -> int:
    if shell("getprop ro.boot.qemu").strip() != "1":
        print(f"ferry: {walk.SERIAL} is not an emulator, and this walk deletes files", file=sys.stderr)
        return 2
    os.makedirs(PICTURES, exist_ok=True)
    steps = [whole, name, dark, folders, recents, notifications, channel, sizes]
    only = [name for name in os.environ.get("ONLY", "").split(",") if name]
    if only:
        steps = [step for step in steps if step.__name__ in only]
    for step in [walk.launch if os.environ.get("RESUMED") else begin, *steps]:
        label = step.__name__
        print(f"    {label}", flush=True)
        try:
            step()
        except (Stopped, subprocess.TimeoutExpired, ValueError) as error:
            picture("failed")
            crash = walk.adb("logcat", "-d", "-b", "crash", "-t", "60")
            if walk.PACKAGE in crash:
                print(crash, file=sys.stderr)
            print(f"ferry: the walk of Settings stopped at {label}: {error}. The screen: {PICTURES}/failed.png", file=sys.stderr)
            return 1
    shell(f"cmd uimode night no; rm -rf {HOME}")
    print(f"    walked. The pictures are in {PICTURES}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
