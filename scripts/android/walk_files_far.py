#!/usr/bin/env python3
"""Files that go a long way (SPEC §9, §10.5, §16.1, §17, §22): over a network that fails, in from other apps, into a
vault, onto the list of places; films and moving pictures; and the same screens from right to left, with large
letters, on their side and wide.

    walk_files_far.py SERIAL APK PACKAGE FAILED.png PICTURES

A fresh install in an emulator, against the Samba server of `make stores-up`. What arrived is compared byte for byte,
on the phone and on the server. The helpers are walk.py's and walk_files_more.py's. It uninstalls PACKAGE first.
ONLY=up,down does the beginning and then those steps; RESUMED=<name of the folder> goes on with the Ferry that is there.
"""

from __future__ import annotations

import os
import re
import struct
import subprocess
import sys
import tempfile
import time
import zlib

import walk
import walk_files_more as more
import walk_panes as panes
import walk_views as views
from walk import Stopped, go_back, launch, nodes, press, reach, see, server, shell, tap, wait, words
from walk_files_more import WORK, field, folder_menu, gone, picture, shown, there

if os.environ.get("RESUMED"):
    walk.NAME = os.environ["RESUMED"]
SHARE = walk.SHARE = f"/shares/ferry/{walk.NAME}"
BIG = int(os.environ.get("BIG", 80))  # megabytes: long enough to be stopped in the middle
PICTURES_DIR = "/sdcard/Pictures"
SECRET = "walk-plank-words"


def begins(text: str):
    """What begins with these words, such as the line at the foot of the screen: “Copying …: it could not be finished”."""
    return [n for n in nodes() if words(n).startswith(text)]


def sum_of(path: str, far: bool = False) -> str:
    out = (server if far else shell)(f"md5sum '{path}' 2>/dev/null").split()
    return out[0] if out else ""


def put(path: str, content: bytes) -> None:
    """A made file, on the phone."""
    with tempfile.NamedTemporaryFile() as file:
        file.write(content)
        file.flush()
        walk.adb("push", file.name, path)


def png(blue: int) -> bytes:
    def chunk(kind: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    rows = b"".join(b"\0" + bytes((x * 4 % 256, y * 4 % 256, blue)[i] for x in range(64) for i in range(3)) for y in range(64))
    header = struct.pack(">IIBBBBB", 64, 64, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


def gif() -> bytes:
    """Two pictures that take turns, one red and one blue, as plain as the format allows: nothing is packed."""
    colors = bytes((200, 30, 30)) + bytes((30, 30, 200)) + bytes(3 * 126)
    out = b"GIF89a" + struct.pack("<HHBBB", 64, 64, 0xF6, 0, 0) + colors + b"\x21\xff\x0bNETSCAPE2.0\x03\x01\0\0\0"
    for color in (0, 1):
        codes = b"".join(b"\x80" + bytes([color]) * min(100, 4096 - at) for at in range(0, 4096, 100)) + b"\x81"
        blocks = b"".join(bytes([len(codes[at : at + 255])]) + codes[at : at + 255] for at in range(0, len(codes), 255))
        out += b"\x21\xf9\x04\x04" + struct.pack("<H", 40) + b"\0\0" + b"\x2c" + struct.pack("<HHHHB", 0, 0, 64, 64, 0)
        out += b"\x07" + blocks + b"\0"
    return out + b"\x3b"


def same_pictures(names: list[str]) -> None:
    """The two of the gallery are in the folder, byte for byte."""
    there_ = [shell(f"md5sum {PICTURES_DIR}/harbor-{one}.png").split()[0] for one in "ab"]
    here = lambda: sorted(line.split()[0] for line in shell(f"md5sum {WORK}/*.png 2>/dev/null").splitlines())
    wait("both pictures in the folder", lambda: here() == sorted(there_))
    found = [name.rsplit("/", 1)[-1] for name in shell(f"ls {WORK}/*.png").split("\n") if name]
    if names and found != names:
        raise Stopped(f"they are called {found}")
    print(f"        {', '.join(found)}", flush=True)
    shell(f"rm {WORK}/*.png")


def work() -> None:
    launch()
    walk.locations()
    for part in ("This Phone", "Ferry", "Harbor"):
        reach(part)
    see("letter.txt")


def far(*parts: str) -> None:
    """A folder on the server."""
    launch()
    walk.locations()
    for part in ("ferry", walk.NAME, *parts):
        reach(part)


def send(row: str, entry: str, *places: str) -> None:
    """Copies or moves what this row is, to somewhere else."""
    walk.button_of(row, "More")
    reach(entry)
    walk.all_places()
    for part in places:
        reach(part)
    tap("Copy Here" if entry.startswith("Copy") else "Move Here")


def begin() -> None:
    wait("the files of the last walk to go", lambda: not shell(f"rm -rf {WORK}; ls -d {WORK} 2>/dev/null").strip())
    walk.fresh_install()
    gallery = [f"{PICTURES_DIR}/harbor-a.png", f"{PICTURES_DIR}/harbor-b.png"]
    shell(
        f"mkdir -p {WORK}/Target {WORK}/Down {PICTURES_DIR}; cd {WORK}; echo one >letter.txt; "
        f"for i in 1 2 3; do echo words-$i >part$i.txt; done; dd if=/dev/urandom of=big.bin bs=1M count={BIG} 2>/dev/null"
    )
    for path, blue in zip(gallery, (30, 200)):
        put(path, png(blue))
    shell("content call --uri content://media --method scan_volume --arg external_primary")
    walk.allow_files()
    walk.add_server()
    walk.browse_server()
    server(f"mkdir -p {SHARE}/Up {SHARE}/Shut; chown -R ferry {SHARE}")


def resumed() -> None:
    walk.server(f"rm -rf {SHARE}/Up/* {SHARE}/Up/.[!.]*")
    walk.keep_listing()
    work()


def press_soon(name: str) -> None:
    """A button of a screen that keeps moving while something is copied."""
    press(wait(f"“{name}”", lambda: [n for n in nodes() if words(n) == name])[0])


def nothing_by_name(listing: str) -> None:
    if "big.bin" in listing.split():
        raise Stopped("a file that is not whole stands under its real name")


def up() -> None:
    """To the server: the strip, Pause, Ferry ended meanwhile, Resume; every byte arrives."""
    work()
    send("big.bin", "Copy To…", "ferry", walk.NAME, "Up")
    strip = wait("the strip", lambda: begins("Copying big.bin"))
    picture("01-strip-up")
    press(strip[0])
    press_soon("Pause")
    see("Paused", part=True)
    nothing_by_name(server(f"ls {SHARE}/Up"))
    picture("02-paused")
    shell(f"am force-stop {walk.PACKAGE}")
    work()
    folder_menu("Transfers")
    see("Copying big.bin")
    nothing_by_name(server(f"ls {SHARE}/Up"))
    picture("03-after-the-end")
    press_soon("Resume")
    same = sum_of(f"{WORK}/big.bin")
    wait("every byte on the server", lambda: sum_of(f"{SHARE}/Up/big.bin", far=True) == same)
    see("Copied big.bin")
    only(server(f"ls -A {SHARE}/Up"), "big.bin")


def only(listing: str, *names: str) -> None:
    if sorted(listing.split()) != sorted(names):
        raise Stopped(f"there should be {names}, and there is {listing.split()}")


def down() -> None:
    """From the server: Cancel leaves nothing behind, and a network that goes and comes back loses nothing."""
    far("Up")
    send("big.bin", "Copy To…", "This Phone", "Ferry", "Harbor", "Down")
    press(wait("the strip", lambda: begins("Copying big.bin"))[0])
    press_soon("Cancel")
    see("Canceled", part=True)
    wait("what was begun to go", lambda: not shell(f"ls -A {WORK}/Down").strip())
    picture("04-canceled")
    far("Up")
    send("big.bin", "Copy To…", "This Phone", "Ferry", "Harbor", "Down")
    press(wait("the strip", lambda: begins("Copying big.bin"))[0])
    try:
        shell("svc wifi disable; svc data disable")
        wait("the copy to notice", lambda: shown("Finished with problems", part=True) or shown("Resume") or shown("Interrupted", part=True))
        nothing_by_name(shell(f"ls -A {WORK}/Down"))
        picture("05-no-network")
    finally:
        shell("svc wifi enable; svc data enable")
    time.sleep(15)
    picture("06-network-back")
    if not there("Down/big.bin"):
        if shown("Resume"):
            tap("Resume")
        else:
            press(wait("the failed one", lambda: [n for n in nodes() if words(n).endswith("ing big.bin")])[0])
            tap("Try the Failed Items Again")
    same = sum_of(f"{SHARE}/Up/big.bin", far=True)
    wait("every byte on the phone", lambda: sum_of(f"{WORK}/Down/big.bin") == same)
    only(shell(f"ls -A {WORK}/Down"), "big.bin")


def refused() -> None:
    """A folder on the server that takes nothing: each file is named, and Try Again brings them when it does."""
    server(f"chown root {SHARE}/Shut; chmod 555 {SHARE}/Shut")
    work()
    press(walk.top_button("More"))
    reach("Select")
    for name in ("part1.txt", "part2.txt", "part3.txt"):
        tap(name)
    tap("Copy To…")
    walk.all_places()
    for part in ("ferry", walk.NAME, "Shut"):
        reach(part)
    tap("Copy Here")
    press(wait("the line that says so", lambda: begins("Copying 3 items"))[0])
    picture("07-failed")
    press(see("Copying 3 items"))
    see("part1.txt")
    see("part3.txt")
    picture("08-each-file")
    server(f"chown ferry {SHARE}/Shut; chmod 755 {SHARE}/Shut")
    tap("Try the Failed Items Again")
    wait("the files on the server", lambda: len(server(f"ls {SHARE}/Shut").split()) == 3)
    if server(f"cat {SHARE}/Shut/part*").split() != ["words-1", "words-2", "words-3"]:
        raise Stopped("what arrived is not what was sent")
    see("Done")
    only(server(f"ls -A {SHARE}/Shut"), "part1.txt", "part2.txt", "part3.txt")


def from_photos() -> None:
    """The system's own picker, which asks for no permission."""
    work()
    folder_menu("Add from Photos…")
    wait("the gallery", lambda: len(begins("Photo taken on")) >= 2)
    for one in begins("Photo taken on")[:2]:
        press(one)
    picture("09-photo-picker")
    press(wait("Done", lambda: [n for n in nodes() if re.match(r"(Done|Add)\b", words(n))])[0])
    same_pictures([])
    if "android.permission.READ_MEDIA_IMAGES: granted=true" in shell(f"dumpsys package {walk.PACKAGE}"):
        raise Stopped("Ferry was given leave to read the gallery")


def pick_both() -> None:
    more.hold("harbor-a.png")
    time.sleep(1)
    tap("harbor-b.png")


def from_files() -> None:
    work()
    folder_menu("Add from Files…")
    # It opens where it was last, which need not be the pictures.
    wait("the system's picker", lambda: shown("harbor-a.png") or shown("Show roots"))
    time.sleep(1)
    if not shown("harbor-a.png"):
        tap("Show roots")
        tap(shell("getprop ro.product.model").strip(), last=True)
        reach("Pictures")
    see("harbor-a.png")
    pick_both()
    press(wait("Select", lambda: [n for n in nodes() if words(n).lower() in ("select", "open")])[0])
    same_pictures(["harbor-a.png", "harbor-b.png"])


def files_app() -> None:
    """Android's own Files, in the folder of the pictures."""
    for package in ("com.google.android.documentsui", "com.android.documentsui"):
        shell(f"am force-stop {package}")
    shell(
        "am start -a android.intent.action.VIEW -t vnd.android.document/root "
        "-d content://com.android.externalstorage.documents/root/primary"
    )
    reach("Pictures")
    see("harbor-a.png")


def pasted() -> None:
    """Two pictures on the clipboard, put there by another app: streams that only it may open to others."""
    files_app()
    pick_both()
    shell("input keycombination KEYCODE_CTRL_LEFT KEYCODE_C")
    time.sleep(1)
    work()
    folder_menu("Paste")
    same_pictures(["harbor-a.png", "harbor-b.png"])


def many() -> None:
    """Several at once, through Android's own sheet. A Ferry that was installed from a release stands there too."""
    files_app()
    for choice in (0, 1):
        pick_both()
        tap("Share")
        ferries = wait("Ferry in the sheet", lambda: [n for n in nodes() if words(n) == "Ferry"])
        press(ferries[min(choice, len(ferries) - 1)])
        time.sleep(3)
        if f" {walk.PACKAGE}/" in shell("dumpsys activity activities | grep topResumedActivity"):
            break
        files_app()
    wait("the question where they go", lambda: shown("Save 2 files to…") or shown("Save Here"))
    if not shown("Save 2 files to…"):
        walk.all_places()
    for part in ("This Phone", "Ferry", "Harbor"):
        reach(part)
    picture("10-two-shared")
    tap("Save Here")
    same_pictures(["harbor-a.png", "harbor-b.png"])


VAULT = f"{walk.NAME}-vault"
PASSWORD = "walk-the-plank"


def left_outside(where: str) -> None:
    """SPEC §10.5: no name from inside a vault and nothing of what is in it stands in Ferry's own storage.

    The name of a file that was moved in does, for a while: in the listing of the folder it was in before.
    """
    if "not debuggable" in shell(f"run-as {walk.PACKAGE} true"):
        return print("        not looked for in Ferry's own storage: this build does not let anybody in", flush=True)
    for text in ("Hideaway", "plank-", SECRET):
        if found := shell(f"run-as {walk.PACKAGE} grep -rl -e {text} . 2>/dev/null").strip():
            raise Stopped(f"{where}, “{text}” is in Ferry's own storage: {found}")
    if "Hideaway" in (inside := shell(f"ls -R {walk.PHONE}-vault")) or "plank" in inside:
        raise Stopped("the vault's own files show a name")
    return None


def open_vault(*parts: str) -> None:
    launch()
    walk.locations()
    reach(VAULT)
    wait("the vault", lambda: shown("Unlock") or shown("Hideaway"))
    if shown("Unlock"):
        unlock()
    for part in parts:
        reach(part)


def unlock() -> None:
    tap("Unlock")
    walk.fill("Password", PASSWORD)
    tap("Unlock")
    see("Hideaway")


def vault() -> None:
    """Into a vault that is unlocked on the way: moved, pasted, and shared by another app while Ferry is ended."""
    launch()
    walk.locations()
    tap("Add Location")
    reach("New Vault")
    walk.fill("Name", VAULT)
    walk.fill("Password", PASSWORD)
    walk.fill("Password again", PASSWORD)
    reach("Create Vault")
    reach("Open Vault")
    press(wait("the vault", lambda: shown("This folder is empty") and [walk.top_button("New Folder")])[0])
    see("Cancel")
    walk.typed("Hideaway")
    tap("New Folder", last=True)
    see("Hideaway")
    walk.locations()
    walk.button_of(VAULT, "More")
    tap("Lock")
    see("Locked")
    shell(f"echo {SECRET} >{WORK}/quiet-note.txt")
    work()
    walk.button_of("quiet-note.txt", "More")
    reach("Move To…")
    walk.all_places()
    reach(VAULT)
    see("Unlock")
    picture("11-locked-destination")
    unlock()
    tap("Hideaway")
    tap("Move Here")
    wait("the file to leave the folder", lambda: not there("quiet-note.txt"))
    open_vault("Hideaway")
    see("quiet-note.txt")
    left_outside("after a move")
    walk.button_of("quiet-note.txt", "More")
    reach("Get Info")
    reach("Copy Path")
    go_back()
    folder_menu("Paste")
    see("Pasted Text.txt")
    picture("12-in-the-vault")
    time.sleep(2)
    left_outside("after Paste")
    tap("quiet-note.txt")
    see(SECRET, part=True)
    go_back()
    cut_off()


def cut_off() -> None:
    """Shared into the vault, and Ferry ended in the middle of it."""
    shell(f"(echo {SECRET}; cat {WORK}/big.bin) >/sdcard/Download/plank-cargo.bin")
    shell("content call --uri content://media --method scan_volume --arg external_primary")

    def known():
        rows = shell("content query --uri content://media/external/file --projection _id:_display_name")
        return re.search(r"_id=(\d+), _display_name=plank-cargo.bin", rows)

    media = f"content://media/external/file/{wait('Android to list the file', known).group(1)}"
    shell(
        f"am start -a android.intent.action.SEND -t application/octet-stream --eu android.intent.extra.STREAM {media} "
        f"--grant-read-uri-permission -n {walk.PACKAGE}/com.roadwaffle.ferry.MainActivity"
    )
    wait("the question where it goes", lambda: shown("Save 1 file to…") or shown("Save Here"))
    if not shown("Save 1 file to…"):
        walk.all_places()
    reach(VAULT)
    tap("Hideaway")
    button = see("Save Here")
    press(button)
    shell(f"am force-stop {walk.PACKAGE}")
    shell("rm /sdcard/Download/plank-cargo.bin")
    print(f"        ended with {shell(f'run-as {walk.PACKAGE} ls no_backup/inbox').split()} in the inbox", flush=True)
    launch()
    time.sleep(8)
    picture("13-after-the-cut")
    left_outside("after an import that was cut off")
    if shell(f"run-as {walk.PACKAGE} ls no_backup/inbox 2>/dev/null").strip():
        raise Stopped("what was shared into the vault still stands outside it")
    open_vault("Hideaway")
    see("quiet-note.txt")
    if shown("plank-cargo.bin"):
        raise Stopped("half a file stands in the vault under its real name")
    picture("14-vault-after")
    folder_menu("Transfers")
    time.sleep(2)
    picture("15-transfers-of-a-vault")
    left_outside("at the end")


def small() -> bool:
    return "pinned" in shell("dumpsys activity activities | grep -i windowingmode=pinned")


def plays() -> bool:
    uid = re.search(r"(?:uid|userId)=(\d+)", shell(f"dumpsys package {walk.PACKAGE}")).group(1)
    return any(f"/{uid}" in x or f":{uid}" in x for x in shell("dumpsys audio | grep state:started").splitlines())


def play() -> None:
    """The button in the middle of the film: uiautomator cannot describe a screen with a player on it."""
    time.sleep(2)
    for _ in range(4):
        shell("input tap 540 1283")
        time.sleep(1.5)
        if plays():
            return
    raise Stopped("the film does not play")


def film() -> None:
    """A film that plays goes on in the small window, unless it stands still or is in a vault."""
    # The emulator's decoder fails on every film it records itself, so this one is a minute of silence, without a
    # picture: a player takes it by what is in it.
    put(f"{WORK}/film.mp4", views.silence(60))
    work()
    reach("film.mp4")
    time.sleep(2)
    shell("input keyevent HOME")
    time.sleep(2)
    if small():
        raise Stopped("a film that stands still went into the small window")
    launch()
    play()
    shell("input keyevent HOME")
    time.sleep(2)
    picture("16-small-window")
    if not small() or not plays():
        raise Stopped("the film does not go on in the small window")
    launch()
    time.sleep(2)
    if small():
        raise Stopped("the film stays small in Ferry")
    picture("17-film-again")
    shell("input keyevent BACK")  # the screen cannot be described while the player is there
    time.sleep(1)
    work()
    walk.button_of("film.mp4", "More")
    reach("Copy To…")
    walk.all_places()
    reach(VAULT)
    if shown("Unlock"):
        unlock()
    tap("Copy Here")
    open_vault()
    see("film.mp4")
    reach("film.mp4")
    play()
    shell("input keyevent HOME")
    time.sleep(2)
    if small():
        raise Stopped("a film in a vault is shown outside Ferry")
    if plays():
        raise Stopped("a film in a vault goes on behind other apps")
    launch()
    shell("input keyevent BACK")
    time.sleep(1)


def moves() -> bool:
    """Whether the middle of the screen changes: Android describes no screen that does."""

    def middle() -> bytes:
        shot = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap"], capture_output=True).stdout
        wide, high = struct.unpack("<II", shot[:8])
        at = len(shot) - wide * high * 4 + (high // 2 * wide + wide // 2) * 4
        return shot[at : at + 3]

    seen = set()
    for _ in range(8):
        seen.add(middle())
        time.sleep(0.15)
    return len(seen) > 1


def moving_picture() -> None:
    """A GIF lies still where animations are off, and moves when it is asked to."""
    put(f"{WORK}/turns.gif", gif())
    work()
    reach("turns.gif")
    see("Play")
    if moves():
        raise Stopped("it moves though animations are off")
    play_at = see("Play")
    press(play_at)
    wait("the picture to move", moves)
    picture("18-gif")
    press(play_at)
    wait("the picture to stand", lambda: not moves())
    see("Play")


def fetched() -> None:
    """A large file of the server says how much of it is here."""
    server(f"mkdir -p {SHARE}/Shown; head -c {BIG}000000 /dev/urandom >{SHARE}/Shown/plans.pdf; chown -R ferry {SHARE}/Shown")
    far("Shown")
    tap("plans.pdf")
    wait("how much is here", lambda: [n for n in nodes() if re.search(r"\d MB of \d+ MB", words(n))])
    picture("19-fetching")
    go_back()
    see("plans.pdf")


def dropped() -> None:
    """A file carried from one pane onto a favorite in the other goes into that folder."""
    shell(f"echo carried >{WORK}/a-cargo.txt")
    work()
    walk.button_of("Target", "More")
    reach("Add to Favorites")
    time.sleep(1)
    folder_menu("Show Two Panes")
    for _ in range(3):  # Harbor, Ferry, This Phone
        press(panes.there(0, "Back"))
        time.sleep(0.7)
    panes.there(0, "Favorites")
    x, y = panes.middle(panes.there(1, "a-cargo.txt"))
    to = panes.middle(panes.there(0, "Target"))
    shell(f"input draganddrop {x} {y} {to[0]} {to[1]} 2500")
    wait("the file in the favorite", lambda: there("Target/a-cargo.txt"))
    wait("the file to leave its folder", lambda: not there("a-cargo.txt"))
    picture("20-two-panes")
    panes.size(panes.TABLET)
    try:
        picture("21-two-panes-wide")
        see("Target", last=True)
    finally:
        size_back()
    panes.menu("Show One Pane")


def size_back() -> None:
    shell("wm size reset; wm density reset")
    time.sleep(3)


def as_it_was() -> None:
    shell(f"cmd locale set-app-locales {walk.PACKAGE} --locales ''")
    shell("settings put system font_scale 1.0")
    shell("settings put system user_rotation 0")
    size_back()


def scrolled_to(name: str) -> None:
    """Scrolls the folder until the row is there: on its side, or with large letters, few rows have room."""
    for _ in range(12):
        now = wait("a screen", nodes)
        if any(words(n) == name for n in now):
            return
        wide, high = walk.screen(now) or (1080, 2400)
        x = walk.column(now, wide, high)
        shell(f"input swipe {x} {high * 7 // 10} {x} {high * 4 // 10} 400")
        time.sleep(1)
    raise Stopped(f"{name} is nowhere in the folder")


def tour(name: str) -> None:
    """The screens of this walk, one after another, for somebody to look at. The folder is open and stays so."""
    see("Harbor")
    picture(f"{name}-1-folder")
    scrolled_to("letter.txt")
    walk.button_of("letter.txt", "More")
    picture(f"{name}-2-menu")
    reach("Copy To…")
    time.sleep(1)
    picture(f"{name}-3-destination")
    go_back()
    folder_menu("Transfers")
    picture(f"{name}-4-transfers")


def looks() -> None:
    """On its side, with the largest letters, from right to left, and on a tablet."""
    for name, change in (
        ("22-side", "settings put system accelerometer_rotation 0; settings put system user_rotation 1"),
        ("23-large", "settings put system font_scale 2.0"),
        ("24-right-to-left", f"cmd locale set-app-locales {walk.PACKAGE} --locales ar"),
        ("25-tablet", f"wm size {panes.TABLET[0]}; wm density {panes.TABLET[1]}"),
    ):
        work()
        try:
            shell(change)
            time.sleep(3)
            tour(name)
        finally:
            as_it_was()


def found(name: str):
    return [n for n in nodes() if words(n) == name or words(n).startswith(f"{name}, ")]


def to_folder(name: str, tab: str) -> None:
    """Show in Folder, from a row of a tab."""
    walk.tab(tab)
    more.hold(name)
    tap("Show in Folder")


def is_marked(name: str) -> bool:
    """A row has the focus, and its name is in a part of it."""
    here = [n.get("bounds") for n in nodes() if n.get("focused") == "true"]
    return any(n.get("bounds") in here for n in found(name))


def in_sight(name: str) -> None:
    """On the screen, and where the keyboard and a screen reader go on from."""
    wait(f"{name} in sight and marked", lambda: is_marked(name))


def view(name: str) -> None:
    folder_menu(name)
    time.sleep(1)
    if shown("Refresh") or shown("Sort By"):
        go_back()


def hidden(on: bool) -> None:
    """The switch of this folder's place. It says what it does, not what it is, and is in the middle of the menu."""
    want, other = ("Show Hidden Files", "Hide Hidden Files") if on else ("Hide Hidden Files", "Show Hidden Files")
    press(walk.top_button("More"))
    wait("the menu", lambda: shown("Refresh") or shown(want) or shown(other))
    for _ in range(4):
        if shown(want) or shown(other):
            break
        shell("input swipe 800 1600 800 900 400")
        time.sleep(1)
    if shown(want):
        tap(want)
    else:
        go_back()


def sought() -> None:
    """Show in Folder: the file in sight and marked, in every view, hidden or not; one that is gone is said."""
    deep = f"{WORK}/Deep"
    shell(f"mkdir -p {deep}; cd {deep}; for i in $(seq 1000 1299); do echo $i >n$i.txt; done; echo hush >.hush.txt")
    work()
    reach("Deep")
    press(walk.top_button("Search"))
    walk.typed("n1250")
    hit = wait("the hit", lambda: found("n1250.txt"))[-1]
    walk.button_of(words(hit), "More")
    tap("Show in Folder")
    in_sight("n1250.txt")
    picture("26-in-sight")
    press(found("n1250.txt")[0])
    see("1250", part=True)
    go_back()
    wait("the folder where it was left", lambda: found("n1250.txt"))
    time.sleep(1)
    if is_marked("n1250.txt"):
        raise Stopped("the mark stays after the file was opened")
    for name in ("Icons", "Tree", "Slideshow"):
        view(name)
        to_folder("n1250.txt", "Recents")
        in_sight("n1250.txt")
        picture(f"27-in-sight-{name.lower()}")
    press(found("n1250.txt")[0])
    see("1250", part=True)
    go_back()
    see("No pictures or films here")
    view("List")
    hidden(True)
    for _ in range(40):
        if found(".hush.txt"):
            break
        shell("input swipe 540 600 540 2200 80")
    press(wait("the hidden file", lambda: found(".hush.txt"))[0])
    see("hush", part=True)
    go_back()
    hidden(False)
    wait("it to be hidden", lambda: not found(".hush.txt"))
    to_folder(".hush.txt", "Recents")
    in_sight(".hush.txt")
    picture("28-hidden-in-sight")
    folder_menu("Show Hidden Files")  # the switch was not touched
    hidden(False)
    shell(f"rm {deep}/n1250.txt")
    to_folder("n1250.txt", "Recents")
    time.sleep(1.5)
    picture("29-not-there")  # with the line that says so, which goes by itself
    # It may be in the list of last time, which is there first.
    wait("the folder without it", lambda: shown("This Phone") and begins("n1") and not found("n1250.txt"))


def sought_slide() -> None:
    """Show in Folder in a folder that is a slideshow: that picture is the one on the screen."""
    shell(f"mkdir -p {WORK}/Slides")
    for n in range(1, 6):
        put(f"{WORK}/Slides/slide{n}.png", png(40 * n))
    work()
    reach("Slides")
    press(wait("the picture", lambda: found("slide4.png"))[0])
    time.sleep(2)
    go_back()
    view("Slideshow")
    see("slide1.png", part=True)
    to_folder("slide4.png", "Recents")
    see("slide4.png", part=True)
    picture("32-slide-in-sight")
    view("List")


def gone_row() -> None:
    """A file that is gone is offered for removal, in Recents and in Favorites; a server without an answer says so."""
    shell(f"cd {WORK}; echo gone >a-gone.txt")
    work()
    walk.button_of("a-gone.txt", "More")
    reach("Add to Favorites")
    time.sleep(1)
    press(found("a-gone.txt")[0])
    see("gone", part=True)
    go_back()
    shell(f"rm {WORK}/a-gone.txt")
    for tab, button in (("Recents", "Remove from Recents"), ("Browse", "Remove from Favorites")):
        walk.tab(tab)
        if tab == "Browse":
            walk.locations()
        tap("a-gone.txt")
        see("That is no longer there")
        picture(f"30-gone-{tab.lower()}")
        tap(button)
        wait("the row to go", lambda: not shown("a-gone.txt"))
    server(f"mkdir -p {SHARE}/Word; echo far words >{SHARE}/Word/a-far.txt; chown -R ferry {SHARE}/Word")
    far("Word")
    walk.button_of("a-far.txt", "More")
    reach("Add to Favorites")
    time.sleep(1)
    walk.locations()
    shell("svc wifi disable; svc data disable")
    try:
        time.sleep(3)
        tap("a-far.txt")
        see("Try Again")
        picture("31-no-answer")
    finally:
        shell("svc wifi enable; svc data enable")
    time.sleep(8)
    tap("Try Again")
    see("far words", part=True)
    go_back()
    server(f"rm {SHARE}/Word/a-far.txt")
    tap("a-far.txt")
    # A server may be slow to say it, and the file was opened meanwhile: it is offered on the way back.
    wait("an answer", lambda: shown("That is no longer there") or shown("Open in Another App") or shown("far words"))
    if not shown("Remove from Favorites"):
        go_back()
    tap("Remove from Favorites")
    wait("the row to go", lambda: not shown("a-far.txt"))


STEPS = [up, down, refused, from_photos, from_files, pasted, many, vault, film, moving_picture, fetched, dropped, sought, sought_slide, gone_row, looks]


def main() -> int:
    if shell("getprop ro.boot.qemu").strip() != "1":
        print(f"ferry: {walk.SERIAL} is not an emulator, and this walk deletes files", file=sys.stderr)
        return 2
    os.makedirs(more.PICTURES, exist_ok=True)
    asked = [name for name in os.environ.get("ONLY", "").split(",") if name]
    steps = [step for step in STEPS if not asked or step.__name__ in asked]
    print(f"    in {walk.NAME}", flush=True)
    for step in [resumed if os.environ.get("RESUMED") else begin, *steps]:
        print(f"    {step.__name__.replace('_', ' ')}", flush=True)
        try:
            step()
        except (Stopped, subprocess.SubprocessError, ValueError) as error:
            picture("failed")
            crash = walk.adb("logcat", "-d", "-b", "crash", "-t", "60")
            if walk.PACKAGE in crash:
                print(crash, file=sys.stderr)
            print(f"ferry: the walk stopped at {step.__name__}: {error}. The screen: {more.PICTURES}/failed.png", file=sys.stderr)
            return 1
    if not os.environ.get("KEEP"):
        server(f"rm -rf {SHARE}")
        shell(f"rm -rf {WORK}")
    print(f"    walked: Android {shell('getprop ro.build.version.release').strip()}. The pictures are in {more.PICTURES}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
