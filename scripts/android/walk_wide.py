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
    """What Ferry calls it. It folds, and it can make calls, so it is a phone at every width."""
    return "This Phone"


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
        return words(min(names, key=lambda n: box(n)[1]))  # a row is one line: its name, then what is known of it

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
    see("Up to date", part=True)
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
    # Under a name of this walk's own: in a folder left by an earlier one they would lie a folder deeper.
    many_in = f"Many {int(time.time())}"
    shell(f"mkdir -p {HOME}/New; for i in $(seq 1 4000); do echo $i > {HOME}/New/f$i.txt; done; mv {HOME}/New '{HOME}/Holiday/{many_in}'")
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
    many = lambda: shell(f"ls '{HOME}/Holiday 2/{many_in}' | wc -l").strip()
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


def later(path: str) -> str:
    """What is in a file of the walk's folder, and nothing if there is none."""
    return shell(f"cat '{HOME}/{path}' 2>/dev/null").strip()


def run_holiday() -> None:
    """Runs the sync from its button in the sidebar, or lets a run that began by itself go on, to its end."""
    for button in [n for n in nodes() if words(n) == "Sync Holiday now"]:
        press(button)
    time.sleep(3)
    wait("the run to end", lambda: not shown("Stop Holiday"))


def conflict_without_trash() -> None:
    """With the trash off, the version not kept is deleted for good, so Ferry asks, and Cancel keeps both."""
    row("Syncs")
    beyond("Holiday")
    beyond("How It Syncs")
    beyond("Trash")
    tap("Off: what a run removes is deleted permanently")
    time.sleep(1)
    shell("input keyevent BACK")
    shell(f": > {HOME}/Holiday/later.txt")
    run_holiday()
    row("Syncs")
    beyond("Holiday")
    beyond("1 conflict")
    keep = f"Keep the Version in {device()} › Ferry/Holiday"
    beyond(keep)
    see("Delete the other version of “later.txt”?")
    picture("14-conflict-asks")
    if later("Holiday 2/later.txt") != "later":
        raise Stopped("the other version was deleted before anybody answered")
    tap("Cancel")
    time.sleep(3)
    if later("Holiday 2/later.txt") != "later":
        raise Stopped("Cancel deleted the other version")
    beyond(keep)
    tap("Keep This One and Delete the Other")
    wait("the version that was not kept to go", lambda: later("Holiday 2/later.txt") == "")
    see("Nothing to resolve")
    gone("Holiday has problems")  # the strip


def own_trash() -> None:
    """A sync's trash is in its folder, and is not listed there."""
    shell(f"mkdir -p '{HOME}/Holiday 2/.sync-trash'; echo own > '{HOME}/Holiday 2/.sync-trash/own.txt'; mkdir '{HOME}/Holiday 2/.mine'")
    row(device())
    enter("Ferry", "Holiday 2")
    see(".mine")  # hidden files are listed
    if shown(".sync-trash"):
        raise Stopped(".sync-trash is listed")
    picture("15-no-trash-listed")
    shell(f"rmdir '{HOME}/Holiday 2/.mine'")


def not_here() -> None:
    """What was never copied is marked, and opens from the folder that has it."""
    shell(f"mkdir -p {HOME}/Raw; echo negative > {HOME}/Raw/raw.txt; echo '*' > {HOME}/Raw/.syncignore; mv {HOME}/Raw {HOME}/Holiday/Raw")
    run_holiday()
    if "Raw" in shell(f"ls '{HOME}/Holiday 2'"):
        raise Stopped("a folder that is not synced was synced")
    row(device())
    enter("Ferry", "Holiday 2")
    see("Not on this device", part=True)
    walk.button_of("Raw", "More")
    see("Open from", part=True)
    for word in ("Copy To…", "Move To…", "Delete"):
        if shown(word):
            raise Stopped(f"what is not here offers {word}")
    picture("16-not-here")
    press(see("Open from", part=True))
    see("raw.txt")
    tap("raw.txt")
    see("negative", part=True)
    shell("input keyevent BACK")


def send(text: str, *more: str) -> None:
    extra = "".join(f" --es android.intent.extra.{more[i]} '{more[i + 1]}'" for i in range(0, len(more), 2))
    shell(f"am start -a android.intent.action.SEND -t text/plain --es android.intent.extra.TEXT '{text}'{extra} -n {walk.PACKAGE}/com.roadwaffle.ferry.MainActivity")
    walk.every_place()


def save_in(place: str) -> None:
    """Chooses in the card that asks where; the same words can be in the sidebar and in what is behind it."""
    left = box(see("Save 1 file to…"))[0]
    before = []

    def still():
        """Where it stands twice in a row: the favorites come after the locations and push them down."""
        nonlocal before
        found = [n for n in nodes() if words(n) == place and abs(box(n)[0] - left) < 60]
        before, last = [box(n) for n in found], before
        return found if before == last else None

    press(wait(f"“{place}” as a place", still)[0])
    tap("Save Here")


def shared_words() -> None:
    """Text another app shares becomes a file, and a link one that opens it."""
    send("flour and water", "SUBJECT", "Bread")
    picture("17-shared-words")
    save_in("Papers")  # a favorite
    wait("the text as a file", lambda: later("Papers/Bread.txt") == "flour and water")
    send("https://example.com/bread")
    save_in("Papers")  # a favorite
    wait("the link as a file", lambda: "<string>https://example.com/bread</string>" in later("Papers/example.com.webloc"))


def damaged() -> None:
    """A file of a vault that was cut short offers nothing that would read it."""
    row("New Vault")
    walk.fill("Name", "Safe")
    walk.fill("Password", "walk-the-plank")
    walk.fill("Password again", "walk-the-plank")
    walk.reach("Create Vault")
    walk.reach("Open Vault")
    wait("the vault", lambda: "vault.cryptomator" in shell(f"ls {HOME}/Safe"))
    wait("the vault in the sidebar", lambda: shown("Unlocked"))
    send("flour and water", "SUBJECT", "Cut")
    save_in("Safe")
    find = f"find {HOME}/Safe/d -type f -name '*.c9r' ! -name 'dirid*'"
    wait("the file in the vault", lambda: shell(find).strip())
    row("Safe")
    tap("Cut.txt")
    see("flour", part=True)
    shell("input keyevent BACK")
    shell(f"for f in $({find}); do head -c 40 $f > /sdcard/cut; cat /sdcard/cut > $f; done; rm /sdcard/cut")
    shell(f"am force-stop {walk.PACKAGE}")
    launch()
    row("Safe")
    if shown("Unlock"):
        tap("Unlock")
        walk.fill("Password", "walk-the-plank")
        tap("Unlock", last=True)
    see("Damaged", part=True)
    walk.button_of("Cut.txt", "More")
    see("Delete")
    for word in ("Copy To…", "Move To…", "Share…", "Share"):
        if shown(word):
            raise Stopped(f"a damaged file offers {word}")
    picture("18-damaged")
    shell("input keyevent BACK")
    tap("Cut.txt")
    see("This file was cut short and cannot be opened. It can be renamed or deleted.")
    shell("input keyevent BACK")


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
    if shell("getprop ro.boot.qemu").strip() != "1":  # it wipes the storage's Ferry folder
        print(f"ferry: {walk.SERIAL} is not an emulator, and this walk deletes files", file=sys.stderr)
        return 2
    os.makedirs(PICTURES, exist_ok=True)
    steps = [begin, rows, closes, folding, a_form, a_sync, while_syncing, after_a_launch, a_favorite, a_selection, a_file, conflict_without_trash, own_trash, not_here, shared_words, damaged, settings, half_open, pictures]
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
