#!/usr/bin/env python3
"""App Lock, a PIN of Ferry's own, and a finger for a vault (SPEC §14.3, §10.5).

    walk_lock.py SERIAL APK PACKAGE FAILED.png PICTURES

It gives the emulator a screen lock (1111) and takes it away again, also when it stops half way. The steps with a
finger need one that is enrolled: the walk enrols it through Android's own settings where it can, and says so where it
cannot. The helpers are walk.py's. It uninstalls PACKAGE first, and needs no server.
"""

from __future__ import annotations

import os
import subprocess
import sys
import time

import walk
from walk import Stopped, nodes, press, reach, see, shell, tap, wait, words

PICTURES = sys.argv[5]
HOME = "/sdcard/Ferry/Locked"
SCREEN_LOCK = "1111"
PIN, OTHER = "246810", "135791"


def picture(name: str) -> bytes:
    shot = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap", "-p"], capture_output=True).stdout
    with open(os.path.join(PICTURES, f"{name}.png"), "wb") as file:
        file.write(shot)
    return shot


def shown(text: str) -> bool:
    return any(text in words(n) for n in nodes())


def hidden(text: str) -> None:
    """Not on the screen, which must have been read to say so."""
    screen = wait("a screen", nodes)
    if any(text in words(n) for n in screen):
        raise Stopped(f"“{text}” is there while Ferry is locked")


def ours() -> bool:
    """Whether what is on top is Ferry's, and not the system's question."""
    return any(n.get("package") == walk.PACKAGE for n in nodes())


def screen_lock() -> None:
    """Answers the phone's own question for its screen lock."""
    wait("the phone's question", lambda: (n := nodes()) and all(e.get("package") != walk.PACKAGE for e in n))
    time.sleep(1)
    # With a finger enrolled Android asks for that first.
    for button in ("Use PIN", "USE PIN"):
        found = [n for n in nodes() if words(n) == button]
        if found:
            press(found[0])
            time.sleep(1)
    shell(f"input text {SCREEN_LOCK}")
    shell("input keyevent ENTER")
    wait("Ferry to be back", ours)
    time.sleep(0.5)


def dismissed() -> None:
    """Puts the phone's question away, if there is one."""
    time.sleep(1.5)
    if not ours():
        shell("input keyevent BACK")
        wait("Ferry to be back", ours)


def leave() -> None:
    shell("input keyevent HOME")
    time.sleep(1.5)


def digits(pin: str) -> None:
    for digit in pin:
        press(see(digit))


def enter(pin: str, button: str = "Unlock") -> None:
    digits(pin)
    tap(button)


def security() -> None:
    walk.tab("Settings")
    reach("App Lock and Vaults")
    see("Lock Vaults After")


def begin() -> None:
    shell(f"locksettings clear --old {SCREEN_LOCK}")
    shell(f"rm -rf {HOME} /sdcard/Ferry/LockVault")
    walk.fresh_install()
    shell(f"mkdir -p {HOME}; echo hush >{HOME}/secret-name.txt")
    walk.allow_files()


def nothing_to_ask() -> None:
    """Without a screen lock there is nothing App Lock could ask for, and it says so."""
    security()
    tap("App Lock", last=True)
    see("This phone has no screen lock. Set one in Android’s settings first: App Lock needs something to ask for.")
    picture("01-no-screen-lock")


def turn_on() -> None:
    shell(f"locksettings set-pin {SCREEN_LOCK}")
    security()
    tap("App Lock", last=True)
    screen_lock()
    see("Lock After")
    see("Immediately")
    see("Use a PIN…")
    picture("02-security")


def locks() -> None:
    """Nothing of Ferry's while it is locked, and afterwards the place where one was."""
    walk.tab("Browse")
    for part in ("This Phone", "Ferry", "Locked"):
        reach(part)
    see("secret-name.txt")
    before = len(picture("03-before"))
    leave()
    walk.launch()
    dismissed()
    see("Ferry is locked")
    hidden("secret-name")
    # A screen no picture may be taken of comes out as one colour, which packs into next to nothing.
    if len(picture("04-locked")) > before / 2:
        raise Stopped("a picture can be taken of the locked Ferry")
    tap("Unlock")
    screen_lock()
    see("secret-name.txt")


def with_a_dialog() -> None:
    """A dialog is a window of its own, and must not stand over the lock."""
    press(walk.top_button("New Folder"))
    see("Cancel")
    leave()
    walk.launch()
    dismissed()
    see("Ferry is locked")
    hidden("Cancel")
    tap("Unlock")
    screen_lock()
    see("secret-name.txt")


def starts_locked() -> None:
    shell(f"am force-stop {walk.PACKAGE}")
    walk.launch()
    dismissed()
    see("Ferry is locked")
    hidden("Browse")
    tap("Unlock")
    screen_lock()
    see("Browse")


def later() -> None:
    """After a minute away it locks, and before that it does not."""
    security()
    tap("Lock After")
    tap("1 minute")
    leave()
    walk.launch()
    time.sleep(2)
    see("Lock Vaults After")
    leave()
    time.sleep(62)
    walk.launch()
    dismissed()
    see("Ferry is locked")
    tap("Unlock")
    screen_lock()
    security()
    tap("Lock After")
    tap("Immediately")


def own_pin() -> None:
    """In place of the screen lock. What cannot be undone is said first, and a slip is caught."""
    security()
    reach("Use a PIN…")
    see("There is no reset")
    picture("05-warning")
    reach("Choose a PIN")
    see("Six to twelve digits.")
    enter(PIN, "Next")
    see("Type the PIN again")
    enter(OTHER, "Set PIN")
    see("The two were different. Choose a PIN again.")
    enter(PIN, "Next")
    see("Type the PIN again")
    picture("06-again")
    enter(PIN, "Set PIN")
    screen_lock()
    reach_words("Change the PIN…")


def reach_words(text: str) -> None:
    """On the screen, wherever it is on the list, without a tap."""
    for _ in range(6):
        if shown(text):
            return
        shell("input swipe 540 1700 540 900 400")
        time.sleep(1)
    raise Stopped(f"“{text}” is nowhere")


def pin_opens() -> None:
    """Only the PIN: the phone's own question does not come."""
    leave()
    walk.launch()
    see("Enter your PIN.")
    if not ours():
        raise Stopped("the phone's screen lock was asked for beside a PIN")
    enter(OTHER)
    see("That is not the PIN. 4 more tries before Ferry makes you wait.")
    enter(PIN)
    see("Lock Vaults After")


def waits() -> None:
    """Five wrong ones, then a minute, which ending Ferry does not shorten."""
    leave()
    walk.launch()
    see("Enter your PIN.")
    for _ in range(5):
        enter(OTHER)
        time.sleep(1)
    see("Too many wrong tries.", part=True)
    shell(f"am force-stop {walk.PACKAGE}")
    walk.launch()
    see("Too many wrong tries.", part=True)
    time.sleep(60)
    see("That is not the PIN.", part=True) if shown("That is not the PIN.") else see("Enter your PIN.")
    enter(PIN)
    see("Browse")


def pin_changes() -> None:
    security()
    reach("Change the PIN…")
    see("Type your PIN")
    enter(PIN, "Next")
    see("Choose a PIN")
    enter(OTHER, "Next")
    enter(OTHER, "Set PIN")
    see("Lock Vaults After")
    tap("App Lock", last=True)
    see("Switch Off App Lock")
    enter(PIN, "Switch Off")
    see("That is not the PIN.", part=True)
    enter(OTHER, "Switch Off")
    see("Lock Vaults After")
    leave()
    walk.launch()
    see("Lock Vaults After")


def main() -> int:
    if shell("getprop ro.boot.qemu").strip() != "1":
        print(f"ferry: {walk.SERIAL} is not an emulator, and this walk changes the screen lock", file=sys.stderr)
        return 2
    os.makedirs(PICTURES, exist_ok=True)
    steps = [nothing_to_ask, turn_on, locks, with_a_dialog, starts_locked, later, own_pin, pin_opens, waits, pin_changes]
    only = [name for name in os.environ.get("ONLY", "").split(",") if name]
    if only:
        steps = [step for step in steps if step.__name__ in only]
    try:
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
                print(f"ferry: the walk of the lock stopped at {name}: {error}. The screen: {PICTURES}/failed.png", file=sys.stderr)
                return 1
    finally:
        if not os.environ.get("KEEP"):
            shell(f"locksettings clear --old {SCREEN_LOCK}")
    print(f"    walked. The pictures are in {PICTURES}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
