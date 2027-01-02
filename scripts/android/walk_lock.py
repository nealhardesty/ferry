#!/usr/bin/env python3
"""App Lock, a PIN of Ferry's own, and a finger for a vault (SPEC §14.3, §10.5).

    walk_lock.py SERIAL APK PACKAGE FAILED.png PICTURES

It gives the emulator a screen lock (1111) and takes it away again, also when it stops half way. The last three
steps enrol fingers of the emulator's own through Android's settings; they go with the screen lock. The helpers are walk.py's. It uninstalls PACKAGE first, and needs no server.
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
    # The field may not have the keys yet while the question slides in, and what is typed then is lost.
    for _ in range(3):
        shell(f"input text {SCREEN_LOCK}")
        shell("input keyevent ENTER")
        end = time.time() + 6
        while time.time() < end and not ours():
            time.sleep(0.5)
        if ours():
            break
    wait("Ferry to be back", ours)
    time.sleep(0.5)


def dismissed() -> None:
    """Puts the phone's question away, if there is one."""
    time.sleep(1.5)
    # Android 12 has a keyboard under it, which takes the first Back.
    for _ in range(3):
        if ours():
            return
        shell("input keyevent BACK")
        time.sleep(1.5)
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
    hidden("secret-name.txt")
    tap("Unlock")
    screen_lock()
    see("secret-name.txt")  # where it was left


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
    see("This Phone")  # in the folder it was left in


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


def touch(finger: int) -> None:
    """A finger on the emulator's sensor, long enough to be read, and off again."""
    walk.adb("emu", "finger", "touch", str(finger))
    time.sleep(0.6)
    walk.adb("emu", "finger", "remove")


def fingers() -> int:
    """How many are enrolled, as the system counts them."""
    found = walk.re.search(r'"count":(\d+)', shell("dumpsys fingerprint"))
    return int(found.group(1)) if found else 0


def enrol(finger: int) -> None:
    """Through Android's own settings, whose pages differ from one Android to the next: whatever leads on is pressed."""
    want = fingers() + 1
    # The way to a first finger closes at once when there is one; a second is added from the list.
    shell(f"am start -a android.settings.FINGERPRINT_{'ENROLL' if want == 1 else 'SETTINGS'}")
    onward = ("add", "add fingerprint", "next", "i agree", "agree", "more", "start", "continue", "got it", "ok")
    end = time.time() + 90
    while fingers() < want:
        if time.time() > end:
            raise Stopped(f"finger {finger} could not be enrolled")
        # Not Ferry's own, which is on the screen until Android's page is.
        shown = [n for n in nodes() if n.get("package") != walk.PACKAGE]
        if not shown:
            time.sleep(0.5)
            continue
        fields = [n for n in shown if n.get("class") == "android.widget.EditText"]
        buttons = [n for n in shown if words(n).lower() in onward and n.get("enabled") == "true"]
        if fields:
            shell(f"input text {SCREEN_LOCK}")
            shell("input keyevent ENTER")
            time.sleep(1.5)
        elif buttons:
            press(buttons[-1])
            time.sleep(1)
        else:
            touch(finger)
            time.sleep(0.4)
    shell("input keyevent HOME")


def asked() -> None:
    """The phone's own question for a finger is there."""
    wait("the phone's question", lambda: (n := nodes()) and any(e.get("package") != walk.PACKAGE and words(e) for e in n) and not ours())
    time.sleep(1)


def finger_opens() -> None:
    """The enrolled finger opens Ferry, another does not."""
    shell(f"locksettings set-pin {SCREEN_LOCK}")
    enrol(1)
    walk.launch()
    security()
    tap("App Lock", last=True)
    asked()
    touch(1)
    see("Lock After")
    leave()
    walk.launch()
    asked()
    touch(2)
    time.sleep(1.5)
    if ours() and not shown("Ferry is locked"):
        raise Stopped("a finger that is not enrolled opened Ferry")
    if ours():
        tap("Unlock")
        asked()
    touch(1)
    see("Lock After")


def finger_opens_vault() -> None:
    """A kept password opens the vault for the finger, and for nobody who only taps."""
    walk.tab("Browse")
    tap("Add Location")
    reach("New Vault")
    walk.fill("Name", "LockVault")
    walk.fill("Password", "walk-the-plank")
    walk.fill("Password again", "walk-the-plank")
    reach("Keep the Password on This Phone")
    see("Use It for Syncs While Ferry Is Closed")
    reach("Create Vault")
    reach("Open Vault")
    see("LockVault")
    walk.tab("Browse")
    walk.button_of("LockVault", "More")
    tap("Lock")
    see("Locked")
    tap("LockVault")
    see("The vault is locked.")
    tap("Unlock")
    asked()
    shell("input keyevent BACK")
    see("Use Fingerprint or Face")
    picture("07-vault-by-finger")
    # With nothing typed the button must do nothing.
    press(see("Unlock"))
    time.sleep(1.5)
    see("Use Fingerprint or Face")
    tap("Use Fingerprint or Face")
    asked()
    touch(1)
    see("This folder is empty", part=True)


def finger_and_pin() -> None:
    """Behind Ferry's own PIN a finger still opens it, until one is added: then the PIN is asked for once."""
    security()
    reach("Use a PIN…")
    reach("Choose a PIN")
    see("Six to twelve digits.")
    enter(PIN, "Next")
    see("Type the PIN again")
    enter(PIN, "Set PIN")
    asked()
    touch(1)
    reach_words("Change the PIN…")
    leave()
    walk.launch()
    asked()
    touch(1)
    see("Lock Vaults After")
    leave()
    enrol(2)
    walk.launch()
    see("A fingerprint or face was added or removed on this phone since the PIN was last entered. Enter your PIN.")
    picture("08-finger-added")
    touch(2)
    time.sleep(1.5)
    see("A fingerprint or face was added or removed", part=True)
    enter(PIN)
    see("Lock Vaults After")
    leave()
    walk.launch()
    asked()
    touch(2)
    see("Lock Vaults After")


def main() -> int:
    if shell("getprop ro.boot.qemu").strip() != "1":
        print(f"ferry: {walk.SERIAL} is not an emulator, and this walk changes the screen lock", file=sys.stderr)
        return 2
    os.makedirs(PICTURES, exist_ok=True)
    steps = [nothing_to_ask, turn_on, locks, with_a_dialog, starts_locked, later, own_pin, pin_opens, waits, pin_changes, finger_opens, finger_opens_vault, finger_and_pin]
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
