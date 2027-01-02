#!/usr/bin/env python3
"""Everyday work with files (SPEC §17.1, §9.1): Get Info, Duplicate, New File, Compress, Extract, a look into a
zip, and Select from a long press.

    walk_files.py SERIAL APK PACKAGE FAILED.png PICTURES

A fresh install in an emulator, with files made here on the phone alone: no server and no account. What Ferry
says it did is looked up on the phone. The helpers are walk.py's. It uninstalls PACKAGE first.
"""

from __future__ import annotations

import hashlib
import io
import os
import re
import socket
import subprocess
import sys
import threading
import time
import zipfile

import walk
from walk import Stopped, launch, nodes, press, reach, see, shell, tap, wait, words

PICTURES = sys.argv[5]
HOME = "/sdcard/Ferry/Work"
LETTER = b"Dear harbour master,\nthe ferry is late.\n"


def put(name: str, content: bytes) -> None:
    subprocess.run(["adb", "-s", walk.SERIAL, "exec-in", "cat >/sdcard/new.bin"], input=content, check=True, timeout=60)
    wait(f"all of {name}", lambda: shell("stat -c %s /sdcard/new.bin").strip() == str(len(content)))
    shell(f"mkdir -p '{os.path.dirname(f'{HOME}/{name}')}'; mv /sdcard/new.bin '{HOME}/{name}'")


def there(name: str) -> bool:
    return shell(f"ls -d '{HOME}/{name}' 2>/dev/null").strip() != ""


def content(name: str) -> bytes:
    return subprocess.run(
        ["adb", "-s", walk.SERIAL, "exec-out", f"cat '{HOME}/{name}'"], capture_output=True, timeout=60
    ).stdout


def picture(name: str) -> None:
    shot = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap", "-p"], capture_output=True)
    with open(os.path.join(PICTURES, f"{name}.png"), "wb") as file:
        file.write(shot.stdout)


def menu_of(row: str, entry: str) -> None:
    walk.button_of(row, "More")
    chosen(entry)


def chosen(entry: str) -> None:
    """From a menu that may be longer than the screen."""
    end = time.time() + 40
    while not (found := [n for n in nodes() if words(n) == entry]):
        if time.time() > end:
            raise Stopped(f"“{entry}” is not in the menu")
        shell("input swipe 800 1700 800 900 300")
        time.sleep(0.5)
    press(found[0])


def begin() -> None:
    gone = lambda: shell("rm -rf /sdcard/Ferry/Work; ls -d /sdcard/Ferry/Work 2>/dev/null").strip() == ""
    wait("the files of the last walk to go", gone)
    walk.fresh_install()
    put("letter.txt", LETTER)
    put("Letters/one.txt", b"1" * 1000)
    put("Letters/Old/two.txt", b"2" * 500)
    packed = io.BytesIO()
    with zipfile.ZipFile(packed, "w", zipfile.ZIP_DEFLATED) as zipped:
        zipped.writestr("inside/note.txt", "Written in the zip.\n")
        zipped.writestr("inside/other.txt", "The one after it.\n")
        zipped.writestr("top.txt", "At the top.\n")
        zipped.writestr("../climbs.txt", "never")
    put("packed.zip", packed.getvalue())
    put("broken.zip", b"PK, and no more")
    walk.allow_files()
    work()


def work() -> None:
    launch()
    walk.tab("Browse")
    for part in ("This Phone", "Ferry", "Work"):
        reach(part)
    see("letter.txt")


def info() -> None:
    menu_of("letter.txt", "Get Info")
    see("TXT text")
    if not any(words(n).endswith("Ferry/Work/letter.txt") for n in nodes()):
        raise Stopped("the full path is not there")
    reach("Calculate")
    wanted = hashlib.sha256(LETTER).hexdigest()
    see(wanted, part=True)
    picture("01-info")
    shell("input keyevent BACK")
    menu_of("Letters", "Get Info")
    see("2 files, 1 folder")
    shell("input keyevent BACK")


def duplicate() -> None:
    menu_of("letter.txt", "Duplicate")
    see("letter 2.txt")
    if content("letter 2.txt") != LETTER:
        raise Stopped("the copy is not the same as the letter")


def new_file() -> None:
    for name in ("Untitled.md", "Untitled 2.md"):
        press(walk.top_button("More"))
        chosen("New Markdown File")
        see(name)
        tap("Create")
        # It opens ready for typing (SPEC §22.2).
        see("Save")
        wait(f"{name} on the phone", lambda: there(name))
        walk.go_back()
        # The first only puts the keyboard away. The editor has the name on it as well.
        on = lambda: [words(n) for n in nodes()]
        if "Save" in on():
            walk.go_back()
        wait("the folder again", lambda: (lambda all: "Save" not in all and name in all)(on()))


def compress() -> None:
    menu_of("Letters", "Compress")
    see("Letters.zip")
    wait("the whole zip", lambda: there("Letters.zip"))
    with zipfile.ZipFile(io.BytesIO(content("Letters.zip"))) as zipped:
        sizes = {i.filename: i.file_size for i in zipped.infolist() if not i.is_dir()}
    if sizes != {"Letters/one.txt": 1000, "Letters/Old/two.txt": 500}:
        raise Stopped(f"the zip holds {sizes}")


def look_inside() -> None:
    """A folder in it, a file in that, the one beside it, and what was unsafe."""
    reach("packed.zip")
    see("A zip is read-only. Extract it to change what is inside.")
    see("1 entry skipped as unsafe.")
    picture("02-zip")
    tap("inside")
    tap("note.txt")
    see("Written in the zip.", part=True)
    see("Read-only")
    walk.go_back()
    tap("other.txt")  # the editor shows text, one file by itself (SPEC §16.2)
    see("The one after it.", part=True)
    for _ in range(3):
        walk.go_back()
    see("letter.txt")


def broken() -> None:
    """It says so, and tries again when asked and not by itself: then what it says would come and go."""
    reach("broken.zip")
    see("Try Again")
    for _ in range(4):
        if not any(words(n) == "Try Again" for n in wait("a screen", nodes)):
            raise Stopped("a zip that cannot be read is tried again by itself")
    picture("02-broken")
    walk.go_back()
    see("letter.txt")


def extract() -> None:
    menu_of("packed.zip", "Extract")
    see("packed")
    wait("what was in it", lambda: there("packed/inside/note.txt") and there("packed/top.txt"))
    if shell("ls /sdcard/Ferry/climbs.txt /sdcard/Ferry/Work/climbs.txt 2>/dev/null").strip():
        raise Stopped("an entry climbed out of the folder")


def select() -> None:
    """From a long press, and then two of them into one zip."""
    row = see("letter.txt")
    left, top, right, bottom = map(int, re.findall(r"\d+", row.get("bounds")))
    x, y = (left + right) // 2, (top + bottom) // 2
    shell(f"input swipe {x} {y} {x} {y} 900")
    chosen("Select")
    see("1 selected")
    reach("letter 2.txt")
    see("2 selected")
    picture("03-select")
    tap("More")
    tap("Compress")
    see("Archive.zip")
    with zipfile.ZipFile(io.BytesIO(content("Archive.zip"))) as zipped:
        if sorted(zipped.namelist()) != ["letter 2.txt", "letter.txt"]:
            raise Stopped(f"the zip holds {zipped.namelist()}")


class Listener:
    """Counts what reaches this computer: a page that may send nothing must not get here by any road."""

    def __init__(self) -> None:
        self.heard: list[str] = []
        self.tcp = socket.create_server(("127.0.0.1", 0))
        self.udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.port = self.tcp.getsockname()[1]
        self.udp.bind(("127.0.0.1", self.port))
        threading.Thread(target=self.streams, daemon=True).start()
        threading.Thread(target=self.packets, daemon=True).start()

    def streams(self) -> None:
        while True:
            link, _ = self.tcp.accept()
            with link:
                link.settimeout(5)
                try:
                    self.heard.append(link.recv(300).decode("latin-1").split("\r\n")[0])
                    link.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                except OSError:
                    self.heard.append("a link")

    def packets(self) -> None:
        while True:
            self.udp.recvfrom(2000)
            self.heard.append("a packet")


def pages() -> None:
    """Markdown and HTML as pages, and what an HTML file may do before and after it is allowed."""
    listener = Listener()
    # The one address Ferry may speak plain http to (network_security.xml): anywhere else the silence would
    # be Android's doing and prove nothing. Packets have no such rule, and go to this computer straight.
    here = f"127.0.0.1:{listener.port}"
    walk.adb("reverse", f"tcp:{listener.port}", f"tcp:{listener.port}")
    put("Pages/a.md", b"# Harbor notes\n\n**Late** again\n\n<b>raw</b>\n")
    put(
        "Pages/b.html",
        f"""<!doctype html><title>t</title><p id=o>Scripts are off</p><img src="http://{here}/picture">
        <link rel=stylesheet href="http://{here}/style"><iframe src="http://{here}/frame"></iframe>
        <script>o.textContent="Scripts are on";console.log("walk: scripts run");
        fetch("http://{here}/fetch").catch(()=>0);
        try{{new WebSocket("ws://{here}/socket")}}catch(e){{}}
        try{{const c=new RTCPeerConnection({{iceServers:[{{urls:"stun:10.0.2.2:{listener.port}"}}]}});c.createDataChannel("x");
        c.createOffer().then(f=>c.setLocalDescription(f))}}catch(e){{}}
        location.href="http://{here}/away"</script>""".encode(),
    )
    # Another program made it, in a folder that is open.
    press(walk.top_button("More"))
    chosen("Refresh")
    reach("Pages")
    tap("a.md")
    see("Harbor notes")
    see("<b>raw</b>", part=True)
    picture("04-markdown")
    tap("Source")
    see("# Harbor notes", part=True)  # the editor is one long text
    walk.go_back()
    walk.adb("logcat", "-c")
    tap("b.html")
    see("Scripts are off")
    time.sleep(3)
    if listener.heard:
        raise Stopped(f"a page with everything off sent {listener.heard}")
    ran = lambda: "walk: scripts run" in walk.adb("logcat", "-d", "-s", "chromium")
    if ran():
        raise Stopped("a script ran before it was allowed")
    # The internet alone: the picture gets here, so the silence before was the fence's doing. No script runs.
    tap("What This Page May Do")
    tap("Load pictures and styles from the internet")
    shell("input keyevent BACK")
    wait("the picture to be asked for", lambda: any("/picture" in x for x in listener.heard))
    time.sleep(3)
    if ran():
        raise Stopped("a script ran with only the internet allowed")
    # Scripts too, and then the internet taken away: the scripts go with it, or one could send by WebRTC.
    tap("What This Page May Do")
    tap("Allow scripts in this file")
    shell("input keyevent BACK")
    # An old WebView does not tell a screen reader of words that a script changed, so the log is asked.
    wait("the script to run", ran)
    time.sleep(3)
    picture("05-scripts")
    print(f"      with both allowed: {sorted(set(listener.heard))}")
    tap("What This Page May Do")
    tap("Load pictures and styles from the internet")
    shell("input keyevent BACK")
    time.sleep(2)
    before = listener.heard
    listener.heard = []
    walk.adb("logcat", "-c")
    tap("Source")
    tap("Preview")
    see("Scripts are off")
    time.sleep(12)
    if ran() or listener.heard:
        raise Stopped(f"with the internet taken away: a script ran: {ran()}, sent: {listener.heard}")
    # From off, one tap on scripts brings the internet along.
    tap("What This Page May Do")
    tap("Allow scripts in this file")
    shell("input keyevent BACK")
    wait("the script to run again", ran)
    wait("the picture again", lambda: any("/picture" in x for x in listener.heard))
    listener.heard += before
    if any("/away" in x for x in listener.heard):
        raise Stopped("the page took the view to another address")
    walk.go_back()
    walk.go_back()


def main() -> int:
    if shell("getprop ro.boot.qemu").strip() != "1":
        print(f"ferry: {walk.SERIAL} is not an emulator, and this walk deletes files", file=sys.stderr)
        return 2
    os.makedirs(PICTURES, exist_ok=True)
    steps = [info, duplicate, new_file, compress, look_inside, broken, extract, select, pages]
    only = [name for name in os.environ.get("ONLY", "").split(",") if name]
    if only:
        steps = [step for step in steps if step.__name__ in only]
    for step in [work if os.environ.get("RESUMED") else begin, *steps]:
        name = step.__name__.replace("_", " ")
        print(f"    {name}", flush=True)
        try:
            step()
        except (Stopped, subprocess.TimeoutExpired, ValueError, zipfile.BadZipFile) as error:
            picture("failed")
            crash = walk.adb("logcat", "-d", "-b", "crash", "-t", "60")
            if walk.PACKAGE in crash:
                print(crash, file=sys.stderr)
            print(f"ferry: the walk of the files stopped at {name}: {error}. The screen: {PICTURES}/failed.png", file=sys.stderr)
            return 1
    print(f"    walked. The pictures are in {PICTURES}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
