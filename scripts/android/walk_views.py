#!/usr/bin/env python3
"""The Tree view and the slideshows (SPEC §17.4, §22.10), links, the icon's shortcuts, and what other apps may
ask (SPEC §21.2, §21.3).

    walk_views.py SERIAL APK PACKAGE FAILED.png PICTURES

A fresh install in an emulator, with files made here on the phone alone: no server and no account. What a slide
shows is read back dot by dot, and what Ferry says it did is looked up on the phone. The helpers are walk.py's
and walk_pictures.py's. It uninstalls PACKAGE first.
"""

from __future__ import annotations

import os
import re
import struct
import subprocess
import sys
import time

import walk
import walk_pictures
from walk import Stopped, launch, nodes, press, reach, see, shell, tap, wait, words
from walk_pictures import BLUE, GREEN, RED, dot, png

walk_pictures.walk = walk
PICTURES = sys.argv[5]
HOME = "/sdcard/Ferry/Views"
CTRL, ALT = 113, 57
KEY: list[str] = []  # the one Ferry made for other apps
HELD = "dumpsys power | grep SCREEN_BRIGHT_WAKE_LOCK"


def put(name: str, content: bytes) -> None:
    path = f"{HOME}/{name}"
    shell(f"mkdir -p '{os.path.dirname(path)}'")
    subprocess.run(["adb", "-s", walk.SERIAL, "exec-in", f"cat >'{path}'"], input=content, check=True, timeout=60)
    wait(f"all of {name}", lambda: shell(f"stat -c %s '{path}'").strip() == str(len(content)))


def there(name: str) -> bool:
    return shell(f"ls -d '{HOME}/{name}' 2>/dev/null").strip() != ""


def picture(name: str) -> None:
    time.sleep(0.7)
    shot = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap", "-p"], capture_output=True)
    with open(os.path.join(PICTURES, f"{name}.png"), "wb") as file:
        file.write(shot.stdout)


def chosen(entry: str) -> None:
    """From a menu that may be longer than the screen."""
    end = time.time() + 40
    while not (found := [n for n in nodes() if words(n) == entry]):
        if time.time() > end:
            raise Stopped(f"“{entry}” is not in the menu")
        shell("input swipe 800 1700 800 1000 300")
        time.sleep(0.5)
    press(found[0])


def view(name: str) -> None:
    press(walk.top_button("More"))
    chosen(name)
    time.sleep(0.5)
    # The menu stays open, so that the list can be seen to change behind it.
    if any(words(n) == "Refresh" or words(n) == "Sort By" for n in nodes()):
        shell("input keyevent BACK")
        # While it closes it still takes the next tap.
        wait("the menu to close", lambda: not any(words(n) in ("Refresh", "Sort By") for n in nodes()))
        time.sleep(0.5)


def shown(text: str) -> bool:
    return any(words(n) == text for n in nodes())


def gone(text: str) -> None:
    wait(f"“{text}” to go", lambda: not shown(text))


def keys(*codes: int) -> None:
    shell(f"input {'keycombination' if len(codes) > 1 else 'keyevent'} " + " ".join(map(str, codes)))
    time.sleep(0.6)


def middle() -> tuple[int, int]:
    width, height = map(int, re.findall(r"(\d+)x(\d+)", shell("wm size"))[-1])
    return width // 2, height * 2 // 5


def near(one, other) -> bool:
    return all(abs(a - b) < 30 for a, b in zip(one, other))


def shows(color: tuple[int, int, int], within: float = 15) -> None:
    end = time.time() + within
    while time.time() < end:
        seen = dot(*middle())
        if near(seen, color):
            return
    raise Stopped(f"the slide is {seen}, not {color}")


def silence(seconds: int) -> bytes:
    data = bytes(8000 * seconds)
    form = struct.pack("<4sIHHIIHH4sI", b"fmt ", 16, 1, 1, 8000, 8000, 1, 8, b"data", len(data))
    return b"RIFF" + struct.pack("<I", 4 + len(form) + len(data)) + b"WAVE" + form + bytes([128]) * len(data)


def begin() -> None:
    wait("the files of the last walk to go", lambda: shell(f"rm -rf {HOME} /sdcard/Send /sdcard/Ferry/Safe; ls -d {HOME} /sdcard/Send /sdcard/Ferry/Safe 2>/dev/null").strip() == "")
    walk.fresh_install()
    # Android's own hint at the first full screen darkens what is behind it.
    shell("settings put secure immersive_mode_confirmations confirmed")
    put("Work/Letters/Old/deep.txt", b"deep")
    put("Work/Letters/one.txt", b"one")
    put("Work/Target/kept.txt", b"kept")
    put("Work/plain.txt", b"plain")
    put("Send/first.txt", b"first\n")
    shell(f"mkdir -p {HOME}/Work/Empty {HOME}/Work/Many; cd {HOME}/Work/Many; for i in $(seq 1000 1249); do echo $i >$i.txt; done")
    for name, color in (("a-red", RED), ("b-blue", BLUE), ("e-green", GREEN)):
        put(f"Trip/{name}.png", png(color, 400, 800))
    put("Trip/d-note.txt", b"no picture")
    # The emulator's decoder fails on every film it records itself, so this one has three seconds of silence and
    # no picture: a player takes it by what is in it. The other can be played by nobody.
    put("Trip/c-film.mp4", silence(3))
    put("Trip/c-gone.mp4", b"no film")
    launch()
    walk.allow_files()
    work()


def follow(link: str) -> None:
    shell(f"am start -W -a android.intent.action.VIEW -d '{link}' -p {walk.PACKAGE}")


def work() -> None:
    """To the files of this walk, by a link: This Phone is the first location of a fresh install."""
    follow("ferry://open?location=1&path=Ferry/Views")
    see("Trip")
    see("Work")


def tree() -> None:
    """Folders open in place, a large one in parts, and every action is there deep down."""
    tap("Work")
    see("plain.txt")
    view("Tree")
    tap("Expand Letters")
    see("one.txt")
    tap("Expand Old")
    see("deep.txt")
    tap("Expand Empty")
    see("Nothing in this folder")
    picture("01-tree")
    walk.button_of("deep.txt", "More")
    see("Get Info")
    if shown("Select"):
        raise Stopped("what is deep in the tree offers to be ticked")
    chosen("Duplicate")
    see("deep 2.txt")
    wait("the copy on the phone", lambda: there("Work/Letters/Old/deep 2.txt"))
    tap("Collapse Letters")
    gone("one.txt")
    tap("Expand Letters")
    see("one.txt")
    if shown("deep.txt"):
        raise Stopped("a folder that was open inside one that closed is open again")


def tree_large() -> None:
    tap("Collapse Letters")
    tap("Collapse Empty")
    tap("Expand Many")
    see("1000.txt")
    end = time.time() + 60
    while not shown("Show 50 more items"):
        if time.time() > end:
            raise Stopped("the end of the first part never came")
        shell("input swipe 500 1800 500 500 60")
    tap("Show 50 more items")
    end = time.time() + 30
    while not shown("1249.txt"):
        if time.time() > end:
            raise Stopped("the rest of the folder never came")
        shell("input swipe 500 1800 500 500 60")
    # By the keyboard, with every folder at once.
    keys(CTRL, ALT, 21)
    see("plain.txt")


def tree_drag() -> None:
    """Carried onto a folder that is closed, held until it opens in its place, and dropped."""
    row, onto = (walk_pictures.item(name) for name in ("plain.txt", "Target"))
    from_, to = ((box[0] + 300, (box[1] + box[3]) // 2) for box in (row, onto))
    shell(f"input draganddrop {from_[0]} {from_[1]} {to[0]} {to[1]} 1500")
    wait("the file in the folder it was dropped on", lambda: there("Work/Target/plain.txt"))


def tree_stays() -> None:
    """Remembered for this folder, and for no other."""
    work()
    see("Trip")
    if shown("Expand Trip"):
        raise Stopped("the folder above is a tree too")
    tap("Work")
    see("Expand Letters")


def slideshow() -> None:
    work()
    tap("Trip")
    see("a-red.png")
    view("Slideshow")
    see("1 of 5")
    see("Not shown, because not a picture or a film Ferry can open: 1")
    shows(RED)
    picture("02-slideshow")
    # Android's reader of the screen can hang on a film, so the button is found once.
    forward = see("Next")
    press(forward)
    see("2 of 5")
    shows(BLUE)
    press(forward)
    time.sleep(2)
    picture("03-slideshow-film")
    press(forward)
    see("Ferry cannot show this file.")
    press(forward)
    shows(GREEN)
    press(forward)
    see("1 of 5")
    tap("Previous")
    see("5 of 5")
    tap("Next")
    see("1 of 5")


def slideshow_plays() -> None:
    """By itself, over the whole screen, through one film to its end, past the other, and round to the first."""
    tap("Slideshow Options")
    tap("4 seconds")
    if "WindowManager" in shell(HELD):
        raise Stopped("the screen is kept on by a slideshow that stands")
    tap("Play")
    shows(BLUE)
    if "WindowManager" not in shell(HELD):
        raise Stopped("the screen may go dark while the slideshow plays")
    picture("04-full-screen")
    shows(GREEN, 40)
    shows(RED)
    x, y = middle()
    shell(f"input tap {x} {y}")
    see("Pause")
    tap("Pause")
    see("Play")
    tap("Full Screen")
    gone("Play")
    shell("input keyevent BACK")
    see("Play")


def slideshow_keys() -> None:
    """Also at a film, whose own controls take the keyboard. That screen may not be described, so the ones beside it are."""
    work()
    tap("Trip")
    see("1 of 5")
    full, forward = see("Full Screen"), see("Next")
    for button in (forward, forward, full):
        press(button)
        time.sleep(2)
    shell("input keyevent BACK")
    time.sleep(2)
    keys(22)
    see("4 of 5")
    keys(21)
    time.sleep(2)
    keys(22)
    see("4 of 5")
    keys(21)
    time.sleep(2)
    keys(62)  # plays the slideshow and not the film alone: it comes to the last picture by itself
    shows(GREEN, 40)
    keys(111)
    see("Play")
    keys(CTRL, 8)
    see("d-note.txt")
    keys(CTRL, 11)
    see("Play")


def slideshow_empty() -> None:
    work()
    tap("Work")
    see("Letters")
    view("Slideshow")
    see("No pictures or films here")
    picture("05-slideshow-empty")
    tap("Show as List")
    see("Letters")


def viewer_slideshow() -> None:
    """From picture to picture, past the film. The text is not counted: it opens in the editor."""
    work()
    tap("Trip")
    see("Play")
    view("List")
    tap("a-red.png")
    see("1 of 5")
    tap("Slideshow")
    shows(BLUE)
    shows(GREEN)
    shows(RED)
    x, y = middle()
    shell(f"input tap {x} {y}")
    see("Stop Slideshow")
    picture("06-viewer")
    tap("Stop Slideshow")
    see("Slideshow")


def box(node) -> list[int]:
    return list(map(int, re.findall(r"\d+", node.get("bounds", "0,0,0,0"))))


def lower_pane() -> None:
    """In the lower of two panes the controls stand clear of the bar at the foot of the window."""
    walk.locations()
    tap("Show Two Panes")
    see("Divider between the panes")
    tap("This Phone", last=True)
    follow("ferry://open?location=1&path=Ferry/Views/Trip")
    see("a-red.png")
    keys(CTRL, 11)
    play = box(see("Play", last=True))
    _, divider, _, _ = box(see("Divider between the panes"))
    if play[1] < divider:
        raise Stopped("the slideshow is not in the lower pane")
    bars = [box(n)[1] for n in nodes() if words(n) in ("Syncs", "Recents") and box(n)[1] > divider]
    if bars and play[3] > min(bars):
        raise Stopped(f"the controls end at {play[3]}, below the top of the bar at {min(bars)}")
    picture("07-lower-pane")
    press(see("Play", last=True))
    gone("Play")
    see("Divider between the panes")
    picture("08-lower-pane-full")
    shell("input keyevent 111")
    see("Play")
    tap("Close Pane")
    gone("Divider between the panes")


def looks() -> None:
    """Pictures for a person to look at: on its side, dark with large text, and as wide as a tablet."""
    shell("settings put system accelerometer_rotation 0; settings put system user_rotation 1")
    follow("ferry://open?location=1&path=Ferry/Views/Trip")
    see("Play")
    picture("09-on-its-side")
    shell("settings put system user_rotation 0; cmd uimode night yes; settings put system font_scale 2.0")
    time.sleep(3)
    see("Play")
    picture("10-dark-large-slideshow")
    follow("ferry://open?location=1&path=Ferry/Views/Work")
    see("Letters")
    keys(CTRL, 10)
    see("Collapse Letters") if shown("Collapse Letters") else tap("Expand Letters")
    picture("11-dark-large-tree")
    shell("cmd uimode night no; settings put system font_scale 1.0; wm size 2560x1600; wm density 320")
    time.sleep(4)
    see("Letters")
    picture("12-tablet-tree")
    usual()
    time.sleep(3)


def usual() -> None:
    """As the emulator was."""
    shell("cmd uimode night no; settings put system font_scale 1.0; settings put system user_rotation 0; wm size reset; wm density reset")


def make_sync() -> None:
    """One sync from folder to folder on the phone, that runs only when it is asked."""
    walk.locations()
    walk.tab("Settings")
    reach("One-Tap Sync")
    tap("This Phone")
    work()
    walk.button_of("Send", "More")
    tap("Sync to This Phone")
    wait("the copy", lambda: content("/sdcard/Send/first.txt") == "first")
    follow("ferry://syncs")
    tap("Send")
    reach("When a file changes on this phone")
    reach("When Ferry opens")
    time.sleep(1)


def content(path: str) -> str:
    return shell(f"cat '{path}' 2>/dev/null").strip()


def links() -> None:
    """To the places they name, with a question before anything runs, and nowhere outside."""
    follow("ferry://open?location=1&path=Ferry/Views/Work")
    see("plain.txt") if there("Work/plain.txt") else see("Letters")
    follow("ferry://open?location=1&path=Ferry/Views/Trip/a-red.png")
    see("1 of 5")
    shell("input keyevent BACK")
    see("Trip")
    follow("ferry://open?location=99&path=x")
    see("This location is not in Ferry")
    picture("13-link-nowhere")
    tap("OK")
    follow("ferry://syncs")
    see("Send")
    shell(f"echo second >{HOME}/Send/second.txt")
    follow(f"ferry://sync/1/run")
    see("Sync “Send” now?")
    picture("14-link-asks")
    tap("Cancel")
    time.sleep(3)
    if content("/sdcard/Send/second.txt"):
        raise Stopped("a link ran a sync that was not agreed to")
    follow(f"ferry://sync/1/run")
    see("Sync “Send” now?")
    press(next(n for n in reversed(nodes()) if words(n) == "Sync Now"))
    wait("the file after a yes", lambda: content("/sdcard/Send/second.txt") == "second")


def open_shortcut(name: str) -> None:
    """From the icon, as a person does: no other app, and no shell, can start where they lead."""
    for turn in range(3):
        shell(f"am force-stop {walk.PACKAGE}; input keyevent HOME")
        time.sleep(2)
        shell("input keyevent KEYCODE_ALL_APPS")
        time.sleep(4)  # the icons move until the list is open
        # The released Ferry may be there too, with the same name.
        icons = wait("Ferry's icon", lambda: [n for n in nodes() if n.get("text") == "Ferry"])
        if turn == len(icons):
            break
        x, y = center(icons[turn])
        shell(f"input swipe {x} {y} {x} {y} 900")
        see(name)
        time.sleep(2)  # its menu moves too
        tap(name)
        time.sleep(3)
        if f"{walk.PACKAGE}/" in shell("dumpsys activity activities | grep topResumedActivity"):
            return
    raise Stopped(f"the shortcut {name} opened no Ferry of this walk")


def center(node) -> tuple[int, int]:
    left, top, right, bottom = map(int, re.findall(r"\d+", node.get("bounds", "")))
    return (left + right) // 2, (top + bottom) // 2


def shortcuts() -> None:
    """Android has them, for this copy of Ferry, and each opens its screen."""
    known = shell(f"dumpsys shortcut | grep -A400 'Package: {walk.PACKAGE}'")
    for name in ("syncs", "recents", "transfers"):
        if f"id={name}" not in known:
            raise Stopped(f"Android does not know the shortcut {name}")
    for name, title in (("Transfers", "Transfers"), ("Recents", "Recents"), ("Syncs", "Syncs")):
        open_shortcut(name)
        see(title)


def ask(action: str, *extras: str) -> None:
    extras = " ".join(extras)
    shell(f"am broadcast -p {walk.PACKAGE} -a com.roadwaffle.ferry.action.{action} {extras}")


def copied_key() -> str:
    """Only Ferry can read the key, so it is copied there and put into its own search field."""
    tap("Key")
    see("Copied")
    launch()
    walk.locations()
    reach("This Phone")
    press(walk.top_button("Search"))
    field = wait("the field", lambda: [n for n in nodes() if n.get("class") == "android.widget.EditText"])[0]
    press(field)
    shell("input keyevent 279")
    found = wait("the key", lambda: [m for n in nodes() if (m := re.fullmatch(r"[0-9a-f]{32}", n.get("text", "")))])
    shell("input keyevent BACK")
    return found[0].group(0)


def automation_page() -> None:
    launch()
    walk.tab("Settings")
    reach("Automation")


def automation() -> None:
    """Nothing without leave, nothing without the key, and then a sync with Ferry closed."""
    shell(f"echo third >{HOME}/Send/third.txt")
    ask("SYNC", "--el sync 1", "--es key 00000000000000000000000000000000")
    automation_page()
    see("Let Other Apps Use Ferry")
    if shown("Key"):
        raise Stopped("a key is offered before it is allowed")
    tap("Let Other Apps Use Ferry")
    see("Key")
    picture("15-automation")
    key = copied_key()
    ask("SYNC", "--el sync 1", "--es key 00000000000000000000000000000000")
    time.sleep(3)
    if content("/sdcard/Send/third.txt"):
        raise Stopped("a request without the key ran a sync")
    automation_page()
    wait("the refusal on the page", lambda: any(words(n).startswith("Refused, ") for n in nodes()))
    shell("input keyevent HOME")
    time.sleep(2)
    shell(f"am kill {walk.PACKAGE}")
    ask("SYNC", "--es sync 1", f"--es key {key}")
    wait("the file, with Ferry closed", lambda: content("/sdcard/Send/third.txt") == "third")
    automation_page()
    wait("that it was accepted", lambda: any(words(n).startswith("Accepted, ") for n in nodes()))
    KEY.append(key)


def vault_locks() -> None:
    """Another app locks the vaults while a slideshow plays in one: nothing of it stays on the screen."""
    launch()
    walk.locations()
    tap("Add Location")
    reach("New Vault")
    walk.fill("Name", "Safe")
    walk.fill("Password", "walk-the-plank")
    walk.fill("Password again", "walk-the-plank")
    reach("Create Vault")
    reach("Open Vault")
    see("Safe")
    work()
    walk.button_of("Trip", "More")
    tap("Copy To…")
    walk.all_places()
    reach("Safe")
    tap("Copy Here")
    wait("the copies in the vault", lambda: len(shell("find /sdcard/Ferry/Safe/d -name '*.c9r' -type f").split()) >= 6)
    walk.locations()
    reach("Safe")
    tap("Trip")
    see("a-red.png")
    view("Slideshow")
    shows(RED)
    tap("Play")
    shows(BLUE)
    ask("LOCK_VAULTS", f"--es key {KEY[0]}")
    wait("the picture to go", lambda: not near(dot(*middle()), BLUE) and "WindowManager" not in shell(HELD))
    time.sleep(2)
    if any(near(dot(*middle()), color) for color in (RED, BLUE, GREEN)) or shown("Play"):
        raise Stopped("the slideshow goes on though its vault is locked")
    picture("16-vault-locked")


STEPS = [
    tree,
    tree_large,
    tree_drag,
    tree_stays,
    slideshow,
    slideshow_plays,
    slideshow_keys,
    slideshow_empty,
    viewer_slideshow,
    lower_pane,
    looks,
    make_sync,
    links,
    shortcuts,
    automation,
    vault_locks,
]


def main() -> int:
    if shell("getprop ro.boot.qemu").strip() != "1":
        print(f"ferry: {walk.SERIAL} is not an emulator, and this walk deletes files", file=sys.stderr)
        return 2
    os.makedirs(PICTURES, exist_ok=True)
    only = [name for name in os.environ.get("ONLY", "").split(",") if name]
    steps = [step for step in STEPS if not only or step.__name__ in only]
    for step in [work if os.environ.get("RESUMED") else begin, *steps]:
        name = step.__name__.replace("_", " ")
        print(f"    {name}", flush=True)
        try:
            step()
        except (Stopped, subprocess.TimeoutExpired, ValueError) as error:
            picture("failed")
            usual()
            crash = walk.adb("logcat", "-d", "-b", "crash", "-t", "60")
            if walk.PACKAGE in crash:
                print(crash, file=sys.stderr)
            print(f"ferry: the walk of the views stopped at {name}: {error}. The screen: {PICTURES}/failed.png", file=sys.stderr)
            return 1
    print(f"    walked. The pictures are in {PICTURES}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
