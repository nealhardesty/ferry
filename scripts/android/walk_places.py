#!/usr/bin/env python3
"""Locations and connections on Android (SPEC §8.3, §8.7, §16.2, §20.2): a server found on the network, a server with
a certificate of its own and the same one after it was renewed, signing in as nobody, one question for a removal
that takes a sync along, and an SD card that is pulled out, put back, and exchanged for another.

    walk_places.py SERIAL APK PACKAGE FAILED.png PICTURES

A fresh install in an emulator. Finding a server needs `make stores-up` and a made-up announcement: no packet of
this computer's network reaches an emulator, so the answer a server would send is sent from inside it, and what it
names is the real Samba on this computer. The certificates are made here by openssl each time, and their server is a
container of this walk alone. The card is the emulator's own virtual disk; what is on it is deleted.
"""

from __future__ import annotations

import atexit
import os
import re
import struct
import subprocess
import sys
import tempfile
import time

import walk
from walk import NAME, Stopped, button_of, fill, go_back, launch, locations, nodes, press, reach, see, shell, tab, tap, wait, words

PICTURES = sys.argv[5]
SERVER = "Attic NAS"
CARD = "Virtual SD card"  # Android's own name for it
TLS_PORT = 18443
TLS_NAME = f"ferry-places-tls-{walk.SERIAL.replace(':', '-').replace('.', '-')}"
RCLONE = "rclone/rclone:1"


def picture(name: str) -> None:
    shot = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap", "-p"], capture_output=True)
    with open(os.path.join(PICTURES, f"{name}.png"), "wb") as file:
        file.write(shot.stdout)


def looks(name: str) -> None:
    """The same screen in the dark and with the largest text."""
    picture(name)
    shell("cmd uimode night yes; settings put system font_scale 2.0")
    time.sleep(3)
    picture(f"{name}-dark-large")
    shell("cmd uimode night no; settings put system font_scale 1.0")
    time.sleep(2)


def on_screen(text: str) -> bool:
    return any(words(n) == text for n in nodes())


def begin() -> None:
    shell("rm -rf /sdcard/Ferry; cmd uimode night no; settings put system font_scale 1.0")
    no_card()
    walk.fresh_install()
    walk.allow_files()


def add_location() -> None:
    launch()
    locations()
    tap("Add Location")
    see("Servers and Accounts")


# ----- A server found on the network -----


def announcement(name: str, address: str, port: int) -> bytes:
    """What a server at home answers when it is asked for file servers (RFC 6762, RFC 6763)."""

    def labels(*parts: str) -> bytes:
        return b"".join(bytes([len(p.encode())]) + p.encode() for p in parts) + b"\0"

    def record(owner: bytes, kind: int, data: bytes, flush: bool = True) -> bytes:
        return owner + struct.pack(">HHIH", kind, 0x8001 if flush else 1, 120, len(data)) + data

    service = labels("_smb", "_tcp", "local")
    instance = labels(name, "_smb", "_tcp", "local")
    host = labels("attic", "local")
    answers = [
        record(service, 12, instance, flush=False),
        record(instance, 33, struct.pack(">HHH", 0, 0, port) + host),
        record(instance, 16, b"\0"),
        record(host, 1, bytes(map(int, address.split(".")))),
    ]
    return struct.pack(">HHHHHH", 0, 0x8400, 0, len(answers), 0, 0) + b"".join(answers)


def announce(name: str, address: str, port: int) -> None:
    packet = "".join(f"\\x{byte:02x}" for byte in announcement(name, address, port))
    shell(f"echo -ne '{packet}' | timeout 2 nc -u -w 1 224.0.0.251 5353")


def find_server() -> None:
    """Asked for first, where Android wants the permission; then the server is there, and one tap fills in the form."""
    walk.keep_listing()
    add_location()
    if int(shell("getprop ro.build.version.sdk")) >= 37:
        reach("Look for Servers on This Network")
        see("Reach servers on your network")
        tap("Allow")
        see("Allow Ferry to find", part=True)
        tap("Allow")
    reach_words("Looking for servers…")
    see("Nothing has answered yet.", part=True)

    def found():
        announce(SERVER, "10.0.2.2", 11445)
        time.sleep(1)
        return on_screen(SERVER)

    wait("the server that announced itself", found)
    looks("01-found")
    reach(SERVER)
    see("10.0.2.2")
    see("11445")
    fill("User name", "ferry")
    fill("Password", "ferry-test-secret")
    reach("Test Connection")
    reach_words("It works")
    reach("Details")
    picture("02-report")
    reach("Add")
    see("ferry-guest")


def reach_words(text: str) -> None:
    """Scrolls until the words are there, without a tap."""
    for _ in range(12):
        if on_screen(text):
            return
        shell("input swipe 540 1700 540 1100 400")
        time.sleep(1)
    see(text)


def nobody() -> None:
    """Signing in with no name at all: the server answers, whatever it lets such a guest see."""
    add_location()
    tap("Windows or NAS Share (SMB)")
    fill("Address", "10.0.2.2")
    fill("445", "11445", clear=3)
    reach("Nobody")
    see("Signs in with no name at all", part=True)
    if on_screen("User name") or on_screen("Password"):
        raise Stopped("nobody is asked for a name or a password")
    reach("Test Connection")
    wait("an answer", lambda: any(words(n) in ("It works", "Details") for n in nodes()))
    picture("03-nobody")


# ----- A certificate of its own -----


def serve(folder: str, name: str) -> str:
    """Starts the server with a new certificate, and returns its fingerprint as Ferry shows it."""
    subprocess.run(["docker", "rm", "-f", TLS_NAME], capture_output=True)
    subprocess.run(
        ["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "30",
         "-subj", f"/CN={name}", "-addext", "subjectAltName=IP:10.0.2.2", "-keyout", f"{folder}/key.pem", "-out", f"{folder}/cert.pem"],
        check=True, capture_output=True,
    )
    os.chmod(f"{folder}/key.pem", 0o644)
    subprocess.run(
        ["docker", "run", "-d", "--rm", "--name", TLS_NAME, "-p", f"127.0.0.1:{TLS_PORT}:8443",
         "-v", f"{folder}:/tls:ro", "--tmpfs", "/data", RCLONE, "serve", "webdav", "/data", "--addr=:8443",
         "--cert=/tls/cert.pem", "--key=/tls/key.pem", "--user=ferry", "--pass=ferry-test-secret"],
        check=True, capture_output=True,
    )
    ready = ["curl", "-sk", "-o", "/dev/null", f"https://127.0.0.1:{TLS_PORT}/"]
    wait("the server with its own certificate", lambda: subprocess.run(ready).returncode == 0)
    said = subprocess.run(
        ["openssl", "x509", "-in", f"{folder}/cert.pem", "-noout", "-fingerprint", "-sha256"], capture_output=True, text=True
    ).stdout
    return said.strip().partition("=")[2]


def shows(fingerprint: str) -> None:
    first = ":".join(fingerprint.split(":")[:8])
    wait(f"the fingerprint {first}", lambda: any(first in words(n) for n in nodes()))


def certificate() -> None:
    """Nothing is added before the person trusts it; what was pressed goes on after; a changed one asks again."""
    folder = tempfile.mkdtemp()
    os.chmod(folder, 0o755)
    atexit.register(lambda: subprocess.run(["docker", "rm", "-f", TLS_NAME], capture_output=True))
    first = serve(folder, "shelf")
    add_location()
    tap("WebDAV or Nextcloud")
    fill("Address", f"https://10.0.2.2:{TLS_PORT}/")
    fill("User name", "ferry")
    fill("Password", "ferry-test-secret")
    reach("Add")
    see("Check the certificate")
    see("shelf")
    shows(first)
    looks("04-certificate")
    tap("Don’t Trust")
    reach_words("The server’s certificate was not accepted.")
    reach("Add")
    see("Check the certificate")
    tap("Trust This Certificate")
    wait("the folder", lambda: on_screen("This folder is empty"))

    second = serve(folder, "shelf again")
    shell("input keyevent HOME")
    launch()
    press(walk.top_button("More"))
    tap("Refresh")
    see("The server’s certificate is not trusted.")
    picture("05-changed")
    reach("Check the Certificate…")
    see("now shows another certificate", part=True)
    shows(second)
    shows(first)
    picture("06-changed-certificate")
    tap("Trust This Certificate")
    wait("the folder again", lambda: on_screen("This folder is empty") and not on_screen("Check the Certificate…"))


# ----- The pages in Settings, and removing -----


def places(name: str, last: bool = False) -> None:
    """The page of a location, or with [last] of the connection of that name."""
    launch()
    tab("Settings")
    reach("Locations and Connections")
    see("A connection is a server or an account.", part=True)
    tap(name, last=last)


def pages() -> None:
    """What a connection and a location say of themselves."""
    places(SERVER, last=True)
    see("Connected, ", part=True)
    reach_words("List the Shares")
    reach("List the Shares")
    see("ferry-guest")
    looks("07-connection")
    places(SERVER)
    see("A folder on a connection")
    picture("08-location")


def remove() -> None:
    """The phone's folder keeps every file when its connection goes, with the sync that used it."""
    shell(f"mkdir -p /sdcard/Ferry/{NAME}; echo kept >/sdcard/Ferry/{NAME}/kept.txt")
    walk.server(f"mkdir -p /shares/ferry/{NAME}-places; chown ferry /shares/ferry/{NAME}-places")
    launch()
    locations()
    reach("This Phone")
    reach("Ferry")
    button_of(NAME, "More")
    tap("Sync This Folder…")
    reach(SERVER)
    reach("ferry")
    reach(f"{NAME}-places")
    tap("Use This Folder")
    reach("Start Syncing")
    wait("the file on the server", lambda: "kept" in walk.server(f"cat /shares/ferry/{NAME}-places/kept.txt 2>/dev/null"))
    places(SERVER, last=True)
    reach("Remove Connection…")
    see("uses it and will be removed too.", part=True)
    picture("09-removal")
    tap("Remove Connection and 1 Sync")
    wait("the list without it", lambda: on_screen("Locations") and not on_screen(SERVER))
    if "kept" not in shell(f"cat /sdcard/Ferry/{NAME}/kept.txt") or "kept" not in walk.server(
        f"cat /shares/ferry/{NAME}-places/kept.txt"
    ):
        raise Stopped("removing a connection took a file along")
    walk.server(f"rm -rf /shares/ferry/{NAME}-places")


# ----- An SD card, which the emulator makes of a file of its own -----


def volume() -> tuple[str, str, str]:
    """Android's name for what is in the slot, its state, and the ID of the card."""
    lines = [line.split() for line in shell("sm list-volumes public").splitlines() if line.startswith("public")]
    return tuple(lines[0]) if lines else ("", "", "")


def new_card() -> None:
    """Formats the card, which makes another one of it: it has another ID then."""
    before = volume()[2]
    if not shell("sm list-disks").split():
        shell("sm set-virtual-disk true")
        time.sleep(3)
    # Android refuses, without a word, while it still reads what is on the disk.
    for _ in range(6):
        shell(f"sm partition {wait('the virtual disk', lambda: shell('sm list-disks').split())[0]} public")
        for _ in range(15):
            name, state, card = volume()
            if state == "mounted" and card != before:
                return
            time.sleep(1)
    raise Stopped("Android made no card of the virtual disk")


def path_of(card: str) -> str:
    return wait("its files", lambda: shell(f"ls -d /storage/{card} 2>/dev/null").split())[0]


def pull() -> None:
    shell(f"sm unmount {volume()[0]}")
    wait("the card to be out", lambda: volume()[1] == "unmounted")


def put_in() -> None:
    shell(f"sm mount {volume()[0]}")
    wait("the card to be in", lambda: volume()[1] == "mounted")


def no_card() -> None:
    shell("sm set-virtual-disk false; sm set-force-adoptable default")


def in_browse(name: str) -> None:
    tab("Browse")
    see(name)


def copy_to(name: str, target: str) -> None:
    """From a folder of the phone that is open, with the menu of the file, to the top of a place."""
    button_of(name, "More")
    reach("Copy To…")
    walk.all_places()
    tap(target, last=True)  # above it, a recent folder says what place it is in
    tap("Copy Here")


def card() -> None:
    """It comes and goes in Browse by itself, and a folder that is open says so."""
    atexit.register(no_card)
    shell("sm set-force-adoptable on")
    launch()
    locations()
    new_card()
    home = path_of(volume()[2])
    in_browse(CARD)
    shell(f"mkdir -p {home}/Trip; echo 'on the card' >{home}/Trip/note.txt")
    picture("10-card")
    tap(CARD)
    reach("Trip")
    see("note.txt")
    press(walk.top_button("More"))
    see("SD cards and USB drives cannot be synced yet")
    go_back()
    pull()
    see(f"“{CARD}” is not connected")
    looks("11-away")
    put_in()
    see("note.txt")
    tap("note.txt")
    see("on the card", part=True)
    go_back()


def refused_name() -> None:
    """What the file system of a card cannot name is refused in words, and nothing else is made instead."""
    launch()
    locations()
    tap(CARD)
    tap("New Folder")
    see("Cancel")
    walk.typed("what?")
    tap("New Folder", last=True)
    see("That name cannot be used there.", part=True)
    picture("12-refused-name")
    if "what" in shell(f"ls {path_of(volume()[2])}"):
        raise Stopped("a folder with another name was made")


def open_work() -> None:
    launch()
    locations()
    reach("This Phone")
    reach("Ferry")
    reach(NAME)


def pulled_while_copying() -> None:
    """Half a file never has the name of a whole one, and the phone's stays as it was."""
    home = path_of(volume()[2])
    shell(f"mkdir -p /sdcard/Ferry/{NAME}; head -c 400000000 /dev/urandom >/sdcard/Ferry/{NAME}/film.bin")
    open_work()
    copy_to("film.bin", CARD)
    half = lambda: [x for x in shell(f"ls -lA {home} 2>/dev/null").splitlines() if re.search(r"ferry|film", x)]
    wait("the copy to begin", half)
    running = shell(f"pidof {walk.PACKAGE}").strip()
    # By luck Ferry lets go in time without it, as in every walk before 0.14.0. Only a debug build can be asked.
    ignored = re.search(r"SigIgn:\s*([0-9a-f]+)", shell(f"run-as {walk.PACKAGE} cat /proc/{running}/status 2>&1"))
    if ignored and not int(ignored[1], 16) & 2:
        raise Stopped("Ferry heeds the signal that Android sends for a card that goes (SIGINT)")
    pull()
    time.sleep(7)  # Android ends an app that holds a file of the card open five seconds after it asked for it
    if shell(f"pidof {walk.PACKAGE}").strip() != running:
        why = shell(f"dumpsys activity exit-info {walk.PACKAGE} | grep -m3 -E 'reason=|status='")
        signals = shell("logcat -d | grep -iE 'vold.*(kill|signal|unmount|open file)' | tail -12")
        raise Stopped(f"Ferry ended as the card went: {why}\n{signals}")
    picture("13-pulled-while-copying")
    left = half()
    if any(line.endswith(" film.bin") for line in left):
        raise Stopped("half a file has the name of the whole one")
    put_in()  # the copy goes on by itself
    whole = f"cmp /sdcard/Ferry/{NAME}/film.bin {home}/film.bin && echo same"
    wait("the whole file on the card", lambda: "same" in shell(whole))
    if (left := half()) and len(left) > 1:
        raise Stopped(f"something was left behind: {left}")


def another_card() -> None:
    """Another one in the same slot is another place; the first waits in Settings, where it can be removed."""
    first = volume()[2]
    launch()
    locations()
    new_card()
    if volume()[2] == first:
        raise Stopped("formatting the card did not make another one of it")
    in_browse(f"{CARD} 2")
    wait("only the new one", lambda: not on_screen(CARD))
    tab("Settings")
    reach("Locations and Connections")
    see("Not connected")
    picture("14-two-cards")
    tap(CARD)
    reach("Remove Location…")
    see("Add Location brings it back.", part=True)
    tap("Remove Location")
    see(f"{CARD} 2")
    wait("the first to go", lambda: not on_screen(CARD))


def usb_drive() -> None:
    """A drive is at a place only file managers see, which adb is not: what is on it is made with Ferry."""
    shell("sm set-force-adoptable off")
    launch()
    locations()
    new_card()
    time.sleep(6)
    # Android lets an app read drives only from its next start after All Files Access was given.
    if on_screen("Tap to open it. Ferry starts again once for this."):
        picture("15-start-again")
        tap("Tap to open it. Ferry starts again once for this.")
        time.sleep(5)
        locations()  # it begins again in the folder it was left in
    see("USB drive")
    if volume()[2] in shell("ls /storage"):
        raise Stopped("the disk is mounted like a card, not like a USB drive")
    picture("15-usb")
    shell(f"mkdir -p /sdcard/Ferry/{NAME}; rm -f /sdcard/Ferry/{NAME}/*; echo 'from the phone' >/sdcard/Ferry/{NAME}/drive.txt")
    drive = next(words(n) for n in nodes() if words(n).startswith(CARD))
    open_work()
    copy_to("drive.txt", drive)
    time.sleep(3)
    shell(f"rm /sdcard/Ferry/{NAME}/drive.txt")
    launch()
    locations()
    tap(drive)
    reach("drive.txt")
    see("from the phone", part=True)
    picture("16-file-on-usb")
    go_back()
    pull()
    see(f"“{drive}” is not connected")


def main() -> int:
    if shell("getprop ro.boot.qemu").strip() != "1":
        print(f"ferry: {walk.SERIAL} is not an emulator, and this walk deletes files", file=sys.stderr)
        return 2
    os.makedirs(PICTURES, exist_ok=True)
    steps = [find_server, nobody, certificate, pages, remove]
    steps += [card, refused_name, pulled_while_copying, another_card, usb_drive]
    only = [name for name in os.environ.get("ONLY", "").split(",") if name]
    if only:
        steps = [step for step in steps if step.__name__ in only]
    for step in [begin, *steps]:
        name = step.__name__.replace("_", " ")
        print(f"    {name}", flush=True)
        try:
            step()
        except (Stopped, subprocess.SubprocessError, ValueError) as error:
            picture("failed")
            crash = walk.adb("logcat", "-d", "-b", "crash", "-t", "60")
            if walk.PACKAGE in crash:
                print(crash, file=sys.stderr)
            print(f"ferry: the walk of the places stopped at {name}: {error}. The screen: {PICTURES}/failed.png", file=sys.stderr)
            return 1
    print(f"    walked. The pictures are in {PICTURES}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
