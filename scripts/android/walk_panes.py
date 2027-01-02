#!/usr/bin/env python3
"""Two panes, on a phone and on a wide screen (SPEC §16.1).

    walk_panes.py SERIAL APK PACKAGE FAILED.png PICTURES

A fresh install in an emulator, with made-up files on the phone alone: no server and no account. Each pane is
a whole Ferry, so each is taken somewhere of its own, shows a file of its own and goes back by itself; files
are copied, moved and dragged between them; and they are swapped, enlarged, turned, arranged and closed. The
helpers are walk.py's, which reads the same first four arguments. It uninstalls PACKAGE first.
"""

from __future__ import annotations

import io
import os
import re
import subprocess
import sys
import time
import wave

import walk
from walk import Stopped, launch, nodes, press, see, shell, tap, wait, words

PICTURES = sys.argv[5]
PHONE = ("1080x2400", 420)  # 411 by 914 dp
TABLET = ("2560x1600", 320)  # 1280 by 800
HOME = "/sdcard/Ferry"
DIVIDER = "Divider between the panes"
TUNE = [0, 0, 0]  # where tune.wav is, and the foot of the first pane's title
PLAY = [0, 0]  # the button of its player


def size(to: tuple[str, int]) -> None:
    shell(f"wm size {to[0]}; wm density {to[1]}")
    time.sleep(3)


def turn(to: int) -> None:
    shell(f"settings put system accelerometer_rotation 0; settings put system user_rotation {to}")
    time.sleep(3)


def picture(name: str) -> None:
    time.sleep(1)
    shot = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap", "-p"], capture_output=True)
    with open(os.path.join(PICTURES, f"{name}.png"), "wb") as file:
        file.write(shot.stdout)


def box(node) -> list[int]:
    return list(map(int, re.findall(r"\d+", node.get("bounds", "0,0,0,0"))))


def middle(node) -> tuple[int, int]:
    left, top, right, bottom = box(node)
    return (left + right) // 2, (top + bottom) // 2


def line() -> tuple[list[int], bool]:
    """Where the divider is, and whether the panes are side by side."""
    at = box(see(DIVIDER))
    return at, at[3] - at[1] > at[2] - at[0]


def within(pane: int, text: str, part: bool = False):
    """What has these words in the first pane (0) or the second (1); None when nothing has."""
    every = nodes()
    parts = [box(n) for n in every if words(n) == DIVIDER]
    if not parts:
        return None
    at = parts[0]
    axis = 0 if at[3] - at[1] > at[2] - at[0] else 1
    begin = min((box(n)[axis] for n in every if words(n) == "Hide Sidebar"), default=0) if axis == 0 else 0
    for node in every:
        if not (text in words(node) if part else words(node) == text):
            continue
        place = middle(node)[axis]
        if pane == 1 and place > at[axis + 2] or pane == 0 and begin + (400 if begin else 0) <= place < at[axis]:
            return [node]
    return None


def there(pane: int, text: str, part: bool = False):
    return wait(f"“{text}” in the {('first', 'second')[pane]} pane", lambda: within(pane, text, part))[0]


def bring(pane: int, name: str) -> None:
    """Scrolls this pane's list down until the name is on the screen."""
    there(pane, "More")
    for _ in range(10):
        if within(pane, name):
            return
        at, side = line()
        if side:
            x = at[0] // 2 if pane == 0 else at[2] + 300
            shell(f"input swipe {x} {at[3] - 200} {x} {at[3] - 500} 300")
        else:
            low = at[1] - 60 if pane == 0 else at[3] + 900
            shell(f"input swipe 400 {low} 400 {low - 500} 300")
        time.sleep(0.7)


def enter(pane: int, *names: str) -> None:
    """Opens folders one in another, or a file at the end."""
    for name in names:
        bring(pane, name)
        press(there(pane, name))


def files(folder: str) -> set[str]:
    return set(shell(f"ls {HOME}/{folder}").split())


def arrives(folder: str, name: str, there_: bool = True) -> None:
    wait(f"{name} {'in' if there_ else 'to leave'} {folder}", lambda: (name in files(folder)) == there_)


def two() -> None:
    if not any(words(n) == DIVIDER for n in nodes()):
        tap("Show Two Panes")
    see(DIVIDER)


def begin() -> None:
    # Just after a start the storage may refuse to delete, and says so to nobody here.
    gone = lambda: shell(f"rm -rf {HOME} /sdcard/.~probe*; ls -d {HOME} 2>/dev/null").strip() == ""
    wait("the files of the last walk to go", gone)
    shell("settings put system accelerometer_rotation 0")
    size(PHONE)
    turn(0)
    walk.fresh_install()
    shell(f"mkdir -p {HOME}/Left/Deep {HOME}/Right")
    shell(f"for i in one two three four; do echo words-of-$i > {HOME}/Left/$i.txt; done; echo right > {HOME}/Right/other.txt")
    sound = io.BytesIO()
    with wave.open(sound, "wb") as out:
        out.setnchannels(1)
        out.setsampwidth(2)
        out.setframerate(8000)
        out.writeframes(b"\x00\x08\x00\xf8" * (8000 * 60))
    for name in ("Left/song.wav", "Right/tune.wav"):
        local = os.path.join(PICTURES, "sound.wav")
        with open(local, "wb") as file:
            file.write(sound.getvalue())
        walk.adb("push", local, f"{HOME}/{name}")
        os.remove(local)
    walk.allow_files()


def stacked() -> None:
    """A phone has one above the other, each in a folder of its own."""
    two()
    at, side = line()
    if side:
        raise Stopped("a phone that is held upright has the panes side by side")
    picture("01-two-panes")
    for pane, folder in ((0, "Left"), (1, "Right")):
        if not within(pane, "Ferry"):
            enter(pane, "This Phone")
        enter(pane, "Ferry", folder)
    there(0, "one.txt")
    there(1, "other.txt")
    picture("02-two-folders")


def each_its_own_file() -> None:
    """A file opens in the pane it was tapped in, and Back works in the pane in use."""
    enter(0, "one.txt")
    there(0, "words-of-one", part=True)
    there(1, "other.txt")
    enter(1, "other.txt")
    there(1, "right", part=True)
    there(0, "words-of-one", part=True)
    picture("03-two-files")
    shell("input keyevent BACK")
    there(1, "tune.wav")
    there(0, "words-of-one", part=True)
    press(there(0, "words-of-one", part=True))
    shell("input keyevent BACK")
    there(0, "four.txt")


def players() -> int:
    uid = re.search(r"userId=(\d+)|uid=(\d+)", shell(f"dumpsys package {walk.PACKAGE}"))
    number = next(x for x in uid.groups() if x)
    return len([x for x in shell("dumpsys audio").splitlines() if f"u/pid:{number}/" in x and "state:started" in x])


def play_button(pane: int, at: tuple[int, ...]) -> tuple[int, int]:
    """Of a player that is open in the pane. A busy emulator may not describe it: then the middle, where the picture has it."""
    end = time.time() + 30
    while time.time() < end:
        if found := within(pane, "Play"):
            return middle(found[0])
        time.sleep(1)
    picture(f"player-{pane}")
    return 540, (231 + at[1]) // 2 if pane == 0 else (at[3] + 160 + 2211) // 2


def both_play() -> None:
    at = line()[0]
    enter(0, "song.wav")
    x, y = play_button(0, at)
    if players():
        raise Stopped("it makes a sound before it is asked to")
    shell(f"input tap {x} {y}")
    wait("one sound to play", lambda: players() == 1)
    # By where they were: a screen that plays is not described.
    shell(f"input tap {TUNE[0]} {TUNE[1]}")
    time.sleep(4)
    shell(f"input tap {PLAY[0]} {PLAY[1]}")
    wait("both to play at once", lambda: players() == 2)
    picture("04-two-sounds")
    shell("input keyevent BACK")
    wait("one to be left", lambda: players() == 1)
    # With no pause: Back belongs to the pane that was touched, whatever is still moving on the screen.
    shell(f"input tap 540 {TUNE[2]}; input keyevent BACK")
    wait("silence", lambda: players() == 0)
    there(0, "song.wav")


def before_playing() -> None:
    x, y = middle(there(1, "tune.wav"))
    TUNE[:] = [x, y, box(there(0, "Left"))[3]]
    at = line()[0]
    shell(f"input tap {x} {y}")
    PLAY[:] = play_button(1, at)
    shell("input keyevent BACK")
    there(1, "tune.wav")


def copy_and_move() -> None:
    for name, word in (("one.txt", "Copy to “Right”"), ("two.txt", "Move to “Right”")):
        bring(0, name)
        x, y = middle(there(0, name))
        shell(f"input swipe {x} {y} {x} {y} 900")
        tap(word)
        arrives("Right", name)
    arrives("Left", "two.txt", there_=False)
    arrives("Left", "one.txt")
    there(1, "two.txt")


def drag() -> None:
    """Within a location a drag moves. Onto a folder's row it goes into that folder."""
    bring(0, "three.txt")
    x, y = middle(there(0, "three.txt"))
    to = middle(there(1, "other.txt"))
    shell(f"input draganddrop {x} {y} {to[0]} {to[1]} 2500")
    arrives("Right", "three.txt")
    arrives("Left", "three.txt", there_=False)
    x, y = middle(there(1, "three.txt"))
    to = middle(there(0, "Deep"))
    shell(f"input draganddrop {x} {y} {to[0]} {to[1]} 1500")
    arrives("Left/Deep", "three.txt")
    there(0, "four.txt")


def menu(entry: str) -> None:
    press(see(DIVIDER))
    tap(entry)


def arranged() -> None:
    menu("Swap Panes")
    there(0, "other.txt")
    there(1, "four.txt")
    menu("Swap Panes")
    there(0, "four.txt")
    menu("Enlarge This Pane")
    wait("one pane", lambda: (lambda all_: all_ and not any(words(n) == DIVIDER for n in all_))(nodes()))
    # The one that waits is named at the foot.
    see("Show the Other Pane")
    see("Right")
    picture("05-enlarged")
    tap("Show the Other Pane")
    there(0, "four.txt")
    there(1, "other.txt")
    at, _ = line()
    shell(f"input swipe 300 {(at[1] + at[3]) // 2} 300 {at[1] + 400} 600")
    moved, _ = line()
    if moved[1] < at[1] + 200:
        raise Stopped("the divider does not follow the finger")
    # Quick, in one jump, and slow, in steps: the line is where the finger is, and neither trails nor runs ahead.
    for steps in ([-300], range(30, 301, 30)):
        before, _ = line()
        y = (before[1] + before[3]) // 2
        moves = "".join(f"input motionevent MOVE 300 {y + step}; " for step in steps)
        shell(f"input motionevent DOWN 300 {y}; {moves}input motionevent UP 300 {y + steps[-1]}")
        time.sleep(1)
        after, _ = line()
        if abs(after[1] - before[1] - steps[-1]) > 6:
            raise Stopped(f"the finger went {steps[-1]} and the divider {after[1] - before[1]}")


def searched() -> None:
    """In the lower pane: the keyboard takes its room, and the field keeps every letter."""
    there(1, "other.txt")
    press(there(1, "Search"))
    field = wait("the field", lambda: [n for n in nodes() if n.get("class") == "android.widget.EditText"])[0]
    press(field)
    for letter in "other":
        shell(f"input text {letter}")
        time.sleep(0.3)
    see("other.txt")
    typed = [n.get("text") for n in nodes() if n.get("class") == "android.widget.EditText"]
    if typed != ["other"]:
        raise Stopped(f"the field holds {typed} and not what was typed")
    picture("05-searched")
    shell("input keyevent BACK")
    time.sleep(1)
    if any(n.get("class") == "android.widget.EditText" for n in nodes()):
        shell("input keyevent BACK")
    there(0, "four.txt")
    there(1, "other.txt")


def turned() -> None:
    enter(0, "four.txt")
    turn(1)
    _, side = line()
    if not side:
        raise Stopped("a phone on its side has the panes one above the other")
    there(0, "words-of-four", part=True)
    there(1, "other.txt")
    picture("06-turned")
    turn(0)
    there(0, "words-of-four", part=True)
    shell("input keyevent BACK")


def after_a_launch() -> None:
    there(0, "four.txt")
    shell("input keyevent HOME")
    time.sleep(2)
    shell(f"am force-stop {walk.PACKAGE}")
    launch()
    see(DIVIDER)
    there(0, "four.txt")
    there(1, "other.txt")


def on_a_tablet() -> None:
    """One sidebar and two panes. What was chosen for this shape of window is kept apart from the phone's."""
    size(TABLET)
    see(DIVIDER)
    picture("07-tablet")
    menu("One Above the Other")
    if line()[1]:
        raise Stopped("the panes are side by side although stacked was chosen")
    picture("08-tablet-stacked")
    menu("Side by Side")
    if not line()[1]:
        raise Stopped("the panes are stacked although side by side was chosen")
    shell("cmd uimode night yes")
    picture("09-tablet-dark")
    shell("cmd uimode night no")
    size(PHONE)


def closed() -> None:
    menu("Show One Pane")
    wait("one pane", lambda: (lambda all_: all_ and not any(words(n) == DIVIDER for n in all_))(nodes()))
    picture("10-one-pane")


def main() -> int:
    if shell("getprop ro.boot.qemu").strip() != "1":  # it wipes the storage's Ferry folder
        print(f"ferry: {walk.SERIAL} is not an emulator, and this walk deletes files", file=sys.stderr)
        return 2
    os.makedirs(PICTURES, exist_ok=True)
    steps = [begin, stacked, each_its_own_file, before_playing, both_play, copy_and_move, drag, arranged, searched, turned, after_a_launch, on_a_tablet, closed]
    if walk.RESUME[2]:
        steps = steps[steps.index(globals()[walk.RESUME[2]]) :]
    stopped = None
    for step in steps:
        print(f"    {step.__name__.replace('_', ' ')}", flush=True)
        try:
            step()
        except (Stopped, subprocess.TimeoutExpired, ValueError, StopIteration) as error:
            stopped = f"{step.__name__.replace('_', ' ')}: {error}"
            picture("failed")
            crash = walk.adb("logcat", "-d", "-b", "crash", "-t", "60")
            if walk.PACKAGE in crash:
                print(crash, file=sys.stderr)
            break
    if not os.environ.get("KEEP"):
        shell("wm size reset; wm density reset; cmd uimode night no; settings put system user_rotation 0")
    if stopped:
        print(f"ferry: the walk of the panes stopped at {stopped}. The screen: {PICTURES}/failed.png", file=sys.stderr)
        return 1
    print(f"    walked. The pictures are in {PICTURES}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
