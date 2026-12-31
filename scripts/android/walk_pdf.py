#!/usr/bin/env python3
"""A PDF is read (SPEC §22.10).

    walk_pdf.py SERIAL APK PACKAGE FAILED.png PICTURES

A fresh install in an emulator, with documents made here on the phone alone: no server and no account. Every
page is a block of a colour of its own with wide margins, so what is on the screen is told by its dots as well
as by its words. The helpers are walk.py's, which reads the same first four arguments. It uninstalls PACKAGE.
ONLY=find,password does the beginning and then those steps.
"""

from __future__ import annotations

import colorsys
import hashlib
import os
import subprocess
import sys
import time

import walk
import walk_pictures
from walk import Stopped, launch, nodes, press, see, shell, tap, wait, words

walk_pictures.walk = walk
PICTURES = sys.argv[5]
HOME = "/sdcard/Ferry/Reading"
PAGES = 12
PAD = bytes.fromhex("28BF4E5E4E758A4164004E56FFFA01082E2E00B6D0683E802F0CA9FE6453697A")
PASSWORD = "secret"
WAY = 1


def colour(page: int, of: int = PAGES) -> tuple[int, int, int]:
    return tuple(round(part * 255) for part in colorsys.hsv_to_rgb((page - 1) / of, 0.55, 0.85))


def rc4(key: bytes, data: bytes) -> bytes:
    box, j, out = list(range(256)), 0, bytearray()
    for i in range(256):
        j = (j + box[i] + key[i % len(key)]) % 256
        box[i], box[j] = box[j], box[i]
    i = j = 0
    for byte in data:
        i = (i + 1) % 256
        j = (j + box[i]) % 256
        box[i], box[j] = box[j], box[i]
        out.append(byte ^ box[(box[i] + box[j]) % 256])
    return bytes(out)


def document(pages: int = PAGES, password: str | None = None) -> bytes:
    """Page 1 has a link to page 5 and one to the web; "harbour" is on pages 3 and 10."""
    ident, key = b"0123456789abcdef", None
    if password:
        padded = (password.encode() + PAD)[:32]
        owner = rc4(hashlib.md5(padded).digest()[:5], padded)
        key = hashlib.md5(padded + owner + (0xFFFFFFFC).to_bytes(4, "little") + ident).digest()[:5]

    def sealed(number: int, data: bytes) -> bytes:
        if key is None:
            return data
        return rc4(hashlib.md5(key + number.to_bytes(3, "little") + b"\0\0").digest()[:10], data)

    kids = b" ".join(b"%d 0 R" % (10 + n) for n in range(pages))
    parts = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Count %d/Kids[%s]>>" % (pages, kids),
        3: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        4: b"<</Type/Annot/Subtype/Link/Border[0 0 0]/Rect[150 560 450 640]/A<</S/GoTo/D[14 0 R/XYZ 0 800 1]>>>>",
        5: b"<</Type/Annot/Subtype/Link/Border[0 0 0]/Rect[150 460 450 540]/A<</S/URI/URI<%s>>>>>"
        % sealed(5, b"https://example.com").hex().encode(),
    }
    for n in range(pages):
        links = b"/Annots[4 0 R 5 0 R]" if n == 0 and pages > 4 else b""
        parts[10 + n] = (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Resources<</Font<</F 3 0 R>>>>/Contents %d 0 R%s>>"
            % (10 + pages + n, links)
        )
        text = b"The harbour of page %d" if n + 1 in (3, 10) else b"The words of page %d"
        stream = b"%.3f %.3f %.3f rg 120 160 360 480 re f 0 g BT /F 20 Tf 160 600 Td (" % tuple(
            part / 255 for part in colour(n + 1)
        )
        stream = sealed(10 + pages + n, stream + text % (n + 1) + b") Tj ET")
        parts[10 + pages + n] = b"<</Length %d>>stream\n%s\nendstream" % (len(stream), stream)
    last = max(parts) + 1
    if key:
        parts[last] = b"<</Filter/Standard/V 1/R 2/O<%s>/U<%s>/P -4>>" % (owner.hex().encode(), rc4(key, PAD).hex().encode())
    body, places = b"%PDF-1.4\n", {}
    for number in sorted(parts):
        places[number] = len(body)
        body += b"%d 0 obj%sendobj\n" % (number, parts[number])
    start, size = len(body), last + 1
    body += b"xref\n0 %d\n0000000000 65535 f \n" % size
    for number in range(1, size):
        body += b"%010d 00000 n \n" % places[number] if number in places else b"0000000000 65535 f \n"
    named = ident.hex().encode()
    lock = b"/Encrypt %d 0 R" % last if key else b""
    return body + b"trailer<</Size %d/Root 1 0 R/ID[<%s><%s>]%s>>\nstartxref\n%d\n%%%%EOF" % (size, named, named, lock, start)


def put(name: str, content: bytes) -> None:
    """Under another name first: a file that is written over in place is not reported by Android."""
    command = ["adb", "-s", walk.SERIAL, "exec-in", f"cat >/sdcard/new.pdf"]
    subprocess.run(command, input=content, check=True, timeout=60)
    wait(f"all of {name}", lambda: shell("stat -c %s /sdcard/new.pdf").strip() == str(len(content)))
    shell(f"mv /sdcard/new.pdf {HOME}/{name}")


def picture(name: str) -> None:
    shot = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap", "-p"], capture_output=True)
    with open(os.path.join(PICTURES, f"{name}.png"), "wb") as file:
        file.write(shot.stdout)


def size() -> tuple[int, int]:
    left, top, right, bottom = walk_pictures.re.findall(r"\d+", nodes()[0].get("bounds", ""))
    return int(right), int(bottom)


def swipe(way: str) -> None:
    """A finger over the middle. It also brings the page's number back."""
    wide, high = size()
    x, y = wide // 2, high // 2
    to = {
        "left": (x + wide // 3, y, x - wide // 3, y),
        "right": (x - wide // 3, y, x + wide // 3, y),
        "up": (x, y + high // 4, x, y - high // 4),
        "down": (x, y - high // 4, x, y + high // 4),
    }[way]
    shell("input swipe %d %d %d %d 150" % to)


def nudge() -> None:
    """Far enough not to be a tap, which would hide the bars, and back the other way next time."""
    global WAY
    wide, high = size()
    shell(f"input swipe {wide // 2} {high // 2} {wide // 2} {high // 2 + 70 * WAY} 80")
    WAY = -WAY


def at(page: str) -> None:
    """The number at the foot, which goes after three seconds: a small push brings it back."""

    def look():
        if any(words(n) == page for n in nodes()):
            return [True]
        nudge()
        return [True] if any(words(n) == page for n in nodes()) else None

    wait(f"“{page}”", look)


def number_of(count: int):
    """The number at the foot, whatever it says."""

    def look():
        nudge()
        return [n for n in nodes() if words(n).startswith("Page ") and words(n).endswith(f" of {count}")]

    return wait("the page's number", look)[0]


def is_page(page: int, dark: bool = False) -> None:
    """Told by a dot of the block, beside its words."""
    wanted = tuple(255 - part for part in colour(page)) if dark else colour(page)

    def look():
        wide, high = size()
        return walk_pictures.near(walk_pictures.dot(wide // 2, high // 2), wanted)

    wait(f"the colour of page {page}{', dark' if dark else ''}", look)


def bars_back() -> None:
    """A tap on the margin, when the bars are hidden."""
    if any(words(n) == "More" for n in wait("a screen", nodes)):
        return
    wide, high = size()
    shell(f"input tap {wide // 12} {high // 2}")
    see("More")
    time.sleep(0.5)


def menu(entry: str) -> None:
    """On its side a phone has no room for all of the menu, which scrolls."""
    bars_back()
    press(walk.top_button("More"))
    see("Page Layout")
    wide, high = size()
    for _ in range(4):
        if any(words(n) == entry for n in nodes()):
            break
        shell(f"input swipe {wide - 300} {high * 3 // 4} {wide - 300} {high // 3} 300")
        time.sleep(0.5)
    tap(entry)
    # A closing menu still takes the next touch.
    walk.wait("the menu to go", lambda: (now := nodes()) and not any(words(n) in ("Page Layout", "Trim Margins") for n in now))
    time.sleep(0.5)


def open_(name: str) -> None:
    launch()
    for _ in range(6):
        if any(words(n) == "Browse" for n in nodes()) and any(words(n) == "This Phone" for n in nodes()):
            break
        walk.go_back()
    walk.tab("Browse")
    for part in filter(None, ("This Phone", "Ferry", "Reading", name)):
        walk.reach(part)


def begin() -> None:
    gone = lambda: shell(f"rm -rf {HOME} /sdcard/Ferry/Safe; ls -d {HOME} /sdcard/Ferry/Safe 2>/dev/null").strip() == ""
    wait("the files of the last walk to go", gone)
    shell("settings put system accelerometer_rotation 0; settings put system user_rotation 0; cmd uimode night no")
    walk.fresh_install()
    shell(f"mkdir -p {HOME}")
    put("book.pdf", document())
    put("locked.pdf", document(3, PASSWORD))
    put("torn.pdf", document()[:400])
    walk.allow_files()


def reopened() -> None:
    shell(f"am force-stop {walk.PACKAGE}")
    open_("book.pdf")


def scroll() -> None:
    open_("book.pdf")
    at("Page 1 of 12")
    see("File 1 of 3")
    picture("01-scroll")
    for _ in range(3):
        swipe("up")
    time.sleep(2)
    if any(words(n) == "Page 1 of 12" for n in nodes()):
        raise Stopped("three swipes up did not leave the first page")


def go_to() -> None:
    """By its number, by its picture, and back to where one was."""
    for number, page in (("9", 9), ("400", 12)):
        press(number_of(12))
        see("Go to Page")
        walk.typed(number)
        tap("Go")
        at(f"Page {page} of 12")
    back = see("Back to Page ", part=True)
    page = words(back).split()[-1]
    press(back)
    at(f"Page {page} of 12")
    press(walk.top_button("Contents"))
    see("Bookmarks")
    picture("02-contents")
    # Back closes the list, and not the book.
    walk.go_back()
    wait("the list to close", lambda: not any(words(n) == "Bookmarks" for n in nodes()))
    press(walk.top_button("Contents"))
    tap("Page 7")
    at("Page 7 of 12")


def one_page() -> None:
    menu("One Page")
    at("Page 7 of 12")
    is_page(7)
    picture("03-one-page")
    swipe("left")
    at("Page 8 of 12")
    is_page(8)
    swipe("right")
    at("Page 7 of 12")


def ends() -> None:
    """At the last page a swipe goes to no other file."""
    for _ in range(7):
        swipe("left")
        time.sleep(0.7)
    at("Page 12 of 12")
    is_page(12)
    see("File 1 of 3")


def bars() -> None:
    """A tap hides them, and the next brings them back."""
    wide, high = size()
    shell(f"input tap {wide // 2} {high // 2}")
    wait("the bar to go", lambda: not any(words(n) == "Contents" for n in nodes()))
    is_page(12)
    shell(f"input tap {wide // 2} {high // 2}")
    see("Contents")
    # A push up or down, where nothing scrolls, is not a tap.
    swipe("up")
    time.sleep(1)
    see("Contents")


def two_pages() -> None:
    """One on an upright phone, two on its side, at the same page."""
    menu("Two Pages")
    at("Page 12 of 12")
    shell("settings put system user_rotation 1")
    time.sleep(3)
    at("Pages 11 and 12 of 12")
    picture("04-two-pages")
    swipe("right")
    at("Pages 9 and 10 of 12")
    menu("Two Pages, Title Page Alone")
    at("Pages 8 and 9 of 12")
    menu("Right to Left")
    swipe("right")
    at("Pages 10 and 11 of 12")
    picture("05-right-to-left")
    menu("Right to Left")
    shell("settings put system user_rotation 0")
    time.sleep(3)
    at("Page 10 of 12")
    menu("One Page")


def find() -> None:
    press(walk.top_button("More"))
    see("Dark Pages")
    here = [n for n in nodes() if words(n) == "Find in Document"]
    if not here:
        if int(shell("getprop ro.build.version.sdk")) >= 35:
            raise Stopped("this Android can search, and it is not offered")
        print("        skipped: this Android cannot search in a PDF, and it is not offered")
        walk.go_back()
        return
    press(here[0])
    time.sleep(1)
    walk.typed("HARBOUR")
    see("1 of 2")
    at("Page 10 of 12")
    picture("06-found")
    tap("Next")
    see("2 of 2")
    at("Page 3 of 12")
    tap("Close")
    see("Contents")


def links() -> None:
    menu("Continuous Scroll")
    menu("One Page")
    # From wherever the steps before have left it, which is further on where nothing can be searched.
    for _ in range(12):
        if any(words(n) == "Page 1" for n in nodes()):
            break
        swipe("right")
        time.sleep(0.7)
    at("Page 1 of 12")
    wide, high = size()
    x, y = page_point(300, 600)
    shell(f"input tap {x} {y}")
    if int(shell("getprop ro.build.version.sdk")) < 35 and not leads():
        print("        skipped: this Android does not say where a PDF's links are")
        return
    at("Page 5 of 12")
    tap("Back to Page 1")
    at("Page 1 of 12")
    # The one to the web leaves Ferry for the browser.
    x, y = page_point(300, 500)
    shell(f"input tap {x} {y}")
    wait("the browser", lambda: walk.PACKAGE not in shell("dumpsys activity activities | grep -m1 ' ResumedActivity:'"))
    launch()
    at("Page 1 of 12")


def leads() -> bool:
    time.sleep(2)
    return any(words(n) == "Back to Page 1" for n in nodes())


def page_point(x: float, y: float) -> tuple[int, int]:
    """A place on the page that is shown, given as a PDF does, from its lower left."""
    page = wait("the page", lambda: [n for n in nodes() if words(n) == "Page 1"])[0]
    left, top, right, bottom = map(int, walk_pictures.re.findall(r"\d+", page.get("bounds")))
    return round(left + (right - left) * x / 600), round(top + (bottom - top) * (800 - y) / 800)


def comfort() -> None:
    """Dark pages, and margins that are cut off."""
    is_page(1)
    menu("Dark Pages")
    is_page(1, dark=True)
    picture("07-dark")
    menu("Dark Pages")
    is_page(1)
    beside = lambda: walk_pictures.dot(size()[0] // 12, size()[1] // 2)
    if walk_pictures.near(beside(), colour(1)):
        raise Stopped("the margin has the colour of the block before anything was cut")
    menu("Trim Margins")
    wait("the margins to go", lambda: walk_pictures.near(beside(), colour(1)))
    picture("08-trimmed")
    menu("Trim Margins")


def twice(x: int, y: int) -> None:
    """Side by side, since one after the other is too slow; but at one moment both would be one tap."""
    shell(f"input tap {x} {y} & sleep 0.1; input tap {x} {y}; wait")


def zoom() -> None:
    """Two taps make it larger; a finger then moves the page, and only at its edge turns it."""
    menu("One Page")
    wide, high = size()
    beside = lambda: walk_pictures.dot(wide // 12, high // 2)
    twice(wide // 2, high // 2)
    wait("the page to grow", lambda: walk_pictures.near(beside(), colour(1)))
    time.sleep(1)
    picture("09-larger")
    shell(f"input swipe {wide // 2} {high // 2} {wide // 2 - 100} {high // 2} 400")
    at("Page 1 of 12")
    twice(wide // 2, high // 2)
    def whole() -> bool:
        page = [n for n in nodes() if words(n) == "Page 1"]
        left, _, right, _ = map(int, walk_pictures.re.findall(r"\d+", page[0].get("bounds"))) if page else (1, 0, 0, 0)
        # Larger than the screen it would be cut off there: its margin must be in sight as well.
        return left == 0 and right == wide and not walk_pictures.near(beside(), colour(1)) and walk_pictures.near(
            walk_pictures.dot(wide // 4, high // 2), colour(1)
        )

    wait("the page to be whole again", whole)


def remembered() -> None:
    """The page, the layout and a bookmark are there after Ferry was ended."""
    menu("One Page")
    for _ in range(3):
        swipe("left")
        time.sleep(0.7)
    at("Page 4 of 12")
    menu("Add Bookmark")
    time.sleep(2)
    shell(f"am force-stop {walk.PACKAGE}")
    open_("book.pdf")
    at("Page 4 of 12")
    is_page(4)
    press(walk.top_button("Contents"))
    tap("Bookmarks")
    see("Page 4")
    press(see("Remove Bookmark"))
    see("No Bookmarks")
    walk.go_back()


def newer() -> None:
    """The file is written anew while it is open: what is shown stays until Show."""
    put("book.pdf", document(6))
    see("There is a newer version of this file.")
    is_page(4)
    tap("Show")
    at("Page 4 of 6")


def password() -> None:
    menu("Next File")
    # The question covers what is behind it, the name of the file included.
    see("This PDF asks for a password")
    if int(shell("getprop ro.build.version.sdk")) < 35 and not any(words(n) == "Enter Password" for n in nodes()):
        see("File 2 of 3")
        print("        skipped: this Android cannot open a PDF with a password, and says so")
        return
    see("Ferry does not keep the password, and asks each time.")
    walk.typed("wrong")
    tap("Open")
    see("That is not its password.")
    walk.typed(PASSWORD)
    tap("Open")
    at("Page 1 of 3")
    see("File 2 of 3")


def in_a_vault() -> None:
    """Open in one pane as its vault is locked in the other: it closes at once, and says so (SPEC §10.5)."""
    launch()
    for _ in range(6):
        if any(words(n) == "Browse" for n in nodes()):
            break
        walk.go_back()
    walk.tab("Browse")
    tap("Add Location")
    walk.reach("New Vault")
    walk.fill("Name", "Safe")
    walk.fill("Password", "walk-the-plank")
    walk.fill("Password again", "walk-the-plank")
    walk.reach("Create Vault")
    see("Safe")
    open_("")
    walk.button_of("book.pdf", "More")
    tap("Copy To…")
    walk.reach("Safe")
    tap("Copy Here")
    wait("the copy in the vault", lambda: shell("find /sdcard/Ferry/Safe/d -name '*.c9r' -type f").strip())
    walk.tab("Browse")
    walk.reach("Safe")
    walk.reach("book.pdf")
    wait("the document", lambda: [n for n in nodes() if words(n) in ("Page 1", "Page 1 of 12", "Page 1 of 6")])
    tap("Show Two Panes")
    # The other pane begins in the vault, and what locks it is a level above.
    press(see("Back", last=True))
    walk.button_of("Safe", "More")
    tap("Lock")
    see("The file that was open here was closed when the vault locked.")
    if any(words(n) == "book.pdf" for n in nodes()):
        raise Stopped("the file is still open after its vault locked")
    picture("10-locked")


def torn() -> None:
    open_("torn.pdf")
    see("This PDF cannot be opened")


def main() -> int:
    if shell("getprop ro.boot.qemu").strip() != "1":
        print(f"ferry: {walk.SERIAL} is not an emulator, and this walk deletes files", file=sys.stderr)
        return 2
    os.makedirs(PICTURES, exist_ok=True)
    steps = [scroll, go_to, one_page, ends, bars, two_pages, find, links, comfort, zoom, remembered, newer, password, torn, in_a_vault]
    only = [name for name in os.environ.get("ONLY", "").split(",") if name]
    if only:
        steps = [step for step in steps if step.__name__ in only]
    # Only the first step opens the book, and the others go on with it.
    if steps[0] is not scroll:
        steps = [reopened, *steps]
    if not os.environ.get("RESUMED"):
        steps = [begin, *steps]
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
        shell("settings put system user_rotation 0")
    if stopped:
        print(f"ferry: the PDF walk stopped at {stopped}. The screen: {PICTURES}/failed.png", file=sys.stderr)
        return 1
    print(f"    walked: Android {shell('getprop ro.build.version.release').strip()}. The pictures are in {PICTURES}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
