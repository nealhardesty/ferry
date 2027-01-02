"""The pictures part of walk.py: thumbnails and the Icons view (SPEC §9.6, §17.4).

The files are of one colour each, and what is on the screen is read back dot by
dot: a symbol, or a picture of another file, does not pass. A picture on the
server, one on the phone, a film the phone records of itself, a PDF; and what
must keep its symbol: a file that is not what its name says, and a PDF on a
server, which would cost a download.
"""

import re
import struct
import subprocess
import time
import zlib

walk = None  # walk.py itself, which has the screen and the phone
RED, BLUE, ORANGE, GREEN = (200, 30, 30), (30, 60, 200), (240, 140, 20), (20, 150, 60)


def png(color, width=600, height=400):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    rows = (b"\0" + bytes(color) * width) * height
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


def pdf(color):
    stream = b"%.3f %.3f %.3f rg 0 0 200 300 re f" % tuple(part / 255 for part in color)
    parts = [b"<</Type/Catalog/Pages 2 0 R>>", b"<</Type/Pages/Kids[3 0 R]/Count 1>>"]
    parts.append(b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 300]/Contents 4 0 R/Resources<<>>>>")
    parts.append(b"<</Length %d>>stream\n%s\nendstream" % (len(stream), stream))
    body, places = b"%PDF-1.4\n", []
    for number, part in enumerate(parts, 1):
        places.append(len(body))
        body += b"%d 0 obj%s endobj\n" % (number, part)
    table = b"".join(b"%010d 00000 n \n" % at for at in places)
    end = b"xref\n0 5\n0000000000 65535 f \n" + table + b"trailer<</Size 5/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF"
    return body + end % len(body)


def on_server(name, content):
    found = subprocess.run(["docker", "ps", "-q", "--filter", "publish=11445"], capture_output=True, text=True)
    command = ["docker", "exec", "-i", found.stdout.split()[0], "sh", "-c", f"cat >{walk.SHARE}/Pictures/{name}"]
    subprocess.run(command, input=content, check=True)


def on_phone(name, content):
    command = ["adb", "-s", walk.SERIAL, "exec-in", f"cat >{walk.PHONE}/Pictures/{name}"]
    subprocess.run(command, input=content, check=True, timeout=60)


def dot(x, y):
    """The colour of one dot of the screen."""
    raw = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap"], capture_output=True, timeout=60).stdout
    width, height = struct.unpack("<II", raw[:8])
    head = len(raw) - width * height * 4
    at = head + (y * width + x) * 4
    return tuple(raw[at : at + 3])


def dp(size):
    found = re.findall(r"density: (\d+)", walk.shell("wm density"))
    return round(size * int(found[-1]) / 160)


def item(name):
    """Where the row or the cell of a file is: what can be tapped and has its name inside."""

    def find():
        for node in walk.nodes():
            if node.get("clickable") == "true" and any(walk.words(n) == name for n in node.iter("node")):
                return [tuple(map(int, re.findall(r"\d+", node.get("bounds", ""))))]
        return None

    return walk.wait(f"“{name}” in the folder", find)[0]


def middle(name, side):
    """The middle of its picture: at the start of a row, or at the top of a cell that is [side] large."""
    left, top, right, bottom = item(name)
    if side is None:
        return left + dp(16 + 20), (top + bottom) // 2
    return (left + right) // 2, top + dp(8 + side / 2)


def near(one, other):
    return all(abs(a - b) <= 14 for a, b in zip(one, other))


def shows(name, color, side=None):
    x, y = middle(name, side)
    walk.wait(f"the picture of {name}", lambda: near(dot(x, y), color))


def shows_none(name, colors, side=None):
    x, y = middle(name, side)
    for _ in range(3):
        if any(near(dot(x, y), color) for color in colors):
            raise walk.Stopped(f"{name} has a picture and should have none")
        time.sleep(1)


def choose(*choices):
    """From the folder's menu, which is longer than the screen of a small phone."""
    walk.press(walk.top_button("More"))
    for words in choices:
        end = time.time() + 60
        while not (found := [n for n in walk.nodes() if walk.words(n) == words]):
            if time.time() > end:
                raise walk.Stopped(f"“{words}” is not in the menu")
            walk.shell("input swipe 800 1500 800 900 300")
        walk.press(found[-1])


def pictures():
    walk.server(f"mkdir -p {walk.SHARE}/Pictures")
    on_server("red.png", png(RED))
    on_server("blue.png", png(BLUE))
    on_server("paper.pdf", pdf(GREEN))
    on_server("broken.png", b"not a picture at all" * 40)
    walk.server(f"chown -R ferry {walk.SHARE}/Pictures")
    walk.tab("Browse")
    walk.tap("ferry")
    walk.reach(walk.NAME)
    walk.tap("Pictures")
    shows("red.png", RED)
    shows("blue.png", BLUE)
    shows_none("paper.pdf", [GREEN])
    shows_none("broken.png", [RED, BLUE])
    choose("Icons")
    walk.shell("input keyevent BACK")
    shows("red.png", RED, 104)
    shows("blue.png", BLUE, 104)
    choose("Large")
    walk.shell("input keyevent BACK")
    shows("blue.png", BLUE, 148)
    # Kept for this folder, and for no other.
    walk.go_back()
    walk.see("Pictures")
    walk.tap("Pictures")
    shows("red.png", RED, 148)
    # A cell has the menu of a row, by a long press, and can be ticked.
    x, y = middle("red.png", 148)
    walk.shell(f"input swipe {x} {y} {x} {y} 900")
    walk.see("Rename")
    walk.shell("input keyevent BACK")
    choose("Select")
    walk.tap("red.png")
    walk.see("1 selected")
    walk.shell("input keyevent BACK")


def pictures_on_phone():
    """Those on the phone itself, a film and a PDF too."""
    walk.shell(f"mkdir -p {walk.PHONE}/Pictures")
    on_phone("orange.png", png(ORANGE))
    on_phone("green.pdf", pdf(GREEN))
    walk.shell("input keyevent HOME")
    walk.shell(f"screenrecord --time-limit 2 --size 720x1280 {walk.PHONE}/Pictures/film.mp4")
    walk.shell(f"am force-stop {walk.PACKAGE}")
    walk.launch()
    walk.tab("Browse")
    walk.reach("This Phone")
    for name in ("Ferry", walk.NAME, "Pictures"):
        walk.reach(name)
    shows("orange.png", ORANGE)
    shows("green.pdf", GREEN)
    # What a film shows is not known, but near its corners, where a symbol has nothing, it is not the background.
    left, top, right, bottom = item("film.mp4")
    x, y = left + dp(16 + 20), (top + bottom) // 2
    corners = [(x + dp(a), y + dp(b)) for a in (-14, 14) for b in (-14, 14)]

    def is_film():
        ground = dot(left + dp(6), y)
        return sum(not near(dot(*corner), ground) for corner in corners) >= 3

    walk.wait("a film's picture", is_film)


def swipe(left=True):
    walk.shell("input swipe 900 1200 150 1200 200" if left else "input swipe 150 1200 900 1200 200")


def twice(done, what):
    """Two taps as quick as a finger's: each command takes a while to begin, so they begin together."""
    for _ in range(8):
        walk.shell("input tap 540 1300 & sleep 0.12; input tap 540 1300; wait")
        time.sleep(1)
        if done():
            return
    raise walk.Stopped(f"two taps did not give {what}")


def next_file():
    """A swipe goes to the next file of the folder, in the folder's order, and past a film; Recents opens a file."""
    walk.press(walk.see("green.pdf"))
    walk.see("Page 1 of 1")
    order = sorted(walk.shell(f"ls {walk.PHONE}/Pictures").split())
    walk.see(f"File {order.index('green.pdf') + 1} of {len(order)}")
    swipe()
    walk.see("orange.png")
    walk.see(f"{order.index('orange.png') + 1} of {len(order)}")
    walk.wait("the picture", lambda: near(dot(540, 1300), ORANGE))
    # Made larger, it is moved about by a finger and stays.
    twice(lambda: near(dot(540, 600), ORANGE), "the picture made larger")
    swipe()
    time.sleep(1)
    walk.see("orange.png")
    twice(lambda: not near(dot(540, 600), ORANGE), "the picture as it was")
    swipe(left=False)
    walk.see("green.pdf")
    swipe(left=False)
    walk.see("film.mp4")
    swipe(left=False)
    walk.see("broken.png")
    walk.see("Open in Another App")
    walk.tab("Recents")
    walk.press(walk.see("orange.png"))
    walk.wait("the picture, from Recents", lambda: near(dot(540, 1300), ORANGE))
    walk.go_back()
    x, y = middle("orange.png", None)
    walk.shell(f"input swipe {x} {y} {x} {y} 900")
    walk.tap("Show in Folder")
    walk.see("Pictures")
    walk.see("film.mp4")


def kept():
    """How many thumbnails Ferry has on the phone. Only a debug build lets anybody look."""
    if "not debuggable" in walk.shell(f"run-as {walk.PACKAGE} true"):
        return None
    return len(walk.shell(f"run-as {walk.PACKAGE} find . -type f").split("thumb")) - 1


def picture_in_vault():
    """Drawn from what the vault decrypts, kept nowhere on the phone, and gone when it locks (SPEC §10.5)."""
    vault = f"{walk.NAME}-seen"
    walk.tab("Browse")
    walk.tap("Add Location")
    walk.reach("New Vault")
    walk.fill("Name", vault)
    walk.fill("Password", "walk-the-plank")
    walk.fill("Password again", "walk-the-plank")
    walk.reach("Create Vault")
    walk.reach("Open Vault")
    walk.see(vault)
    walk.tab("Browse")
    walk.reach("This Phone")
    for name in ("Ferry", walk.NAME, "Pictures"):
        walk.reach(name)
    shows("orange.png", ORANGE)
    walk.button_of("orange.png", "More")
    walk.tap("Copy To…")
    walk.all_places()
    walk.reach(vault)
    walk.tap("Copy Here")
    walk.wait("the copy in the vault", lambda: walk.shell(f"find {walk.PHONE}-seen/d -name '*.c9r' ! -name dirid.c9r -type f").strip())
    before = kept()
    walk.tab("Browse")
    walk.reach(vault)
    shows("orange.png", ORANGE)
    if before is None:
        print("        skipped: this build does not let anybody look at what is kept")
    elif kept() != before:
        raise walk.Stopped("a thumbnail of a vault's file was written to the phone")
    walk.tab("Browse")
    walk.button_of(vault, "More")
    walk.tap("Lock")
    walk.see("Locked")
    walk.reach(vault)
    walk.see("Unlock")
    if any(walk.words(n) == "orange.png" for n in walk.nodes()):
        raise walk.Stopped("a locked vault shows a file")
    walk.tab("Browse")
    walk.button_of(vault, "More")
    walk.tap("Remove Vault…")
    walk.tap("Remove Vault")
    walk.shell(f"rm -rf {walk.PHONE}-seen")


def late_press():
    """A finger held on a row while Ferry stands still brings up the menu, and never opens the row (SPEC §17.1).

    iOS had that fault. Android's own rule holds, and this is to notice if it no longer does."""
    process = walk.shell(f"pidof {walk.PACKAGE}").strip()
    if "not debuggable" in walk.shell(f"run-as {walk.PACKAGE} true"):
        print("        skipped: this build cannot be made to stand still")
        return
    walk.shell(f"mkdir -p {walk.PHONE}/Pictures/Held")
    walk.tab("Browse")
    walk.reach("This Phone")
    for name in ("Ferry", walk.NAME, "Pictures"):
        walk.reach(name)
    x, y = middle("Held", None)
    x += dp(120)
    # Still from before the menu is due until after the finger has gone, and then only until it is due.
    for held, still in ((900, 1.4), (900, 0.75), (1500, 1.0)):
        walk.shell(
            f"input swipe {x} {y} {x} {y} {held} & sleep 0.35; run-as {walk.PACKAGE} kill -STOP {process}; "
            f"sleep {still}; run-as {walk.PACKAGE} kill -CONT {process}; wait"
        )
        time.sleep(1.5)
        shown = [walk.words(n) for n in walk.nodes()]
        if "Rename" not in shown:
            raise walk.Stopped(f"a finger held for {held} ms brought up no menu, with Ferry still for {still} s")
        walk.go_back()
        walk.see("Held")
        if any(walk.words(n) == "This folder is empty" for n in walk.nodes()):
            raise walk.Stopped(f"a finger held for {held} ms opened the folder, with Ferry still for {still} s")
    walk.shell(f"input tap {x} {y}")
    walk.see("This folder is empty")
    walk.go_back()


STEPS = [pictures, pictures_on_phone, next_file, picture_in_vault, late_press]
