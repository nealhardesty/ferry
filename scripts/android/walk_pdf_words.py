#!/usr/bin/env python3
"""The words of a PDF (SPEC §22.10): search, selecting, Show as Text, Read Aloud, two taps on a column.

    walk_pdf_words.py SERIAL APK PACKAGE FAILED.png PICTURES

A fresh install in an emulator, with documents made here: no server and no account. Reading aloud needs a voice on
the phone; where there is none the walk says so and looks at what Ferry says. The helpers are walk.py's and
walk_pdf.py's. It uninstalls PACKAGE first. ONLY=find,aloud does the beginning and then those steps.
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
import time

import walk
import walk_pdf
import walk_pictures
from walk import Stopped, nodes, press, see, shell, tap, wait, words
from walk_pdf import bars_back, looks as choose, menu, open_, picture, put, size

PICTURES = sys.argv[5]
PAGES = 6


def line(x: float, y: float, words_: str, type_: int = 12) -> bytes:
    said = words_.encode("cp1252").replace(b"\\", b"\\\\").replace(b"(", b"\\(").replace(b")", b"\\)")
    return b"BT /F %d Tf %d %d Td (%s) Tj ET\n" % (type_, x, y, said)


def lines(x: float, y: float, *all_: str) -> bytes:
    return b"".join(line(x, y - 15 * n, one) for n, one in enumerate(all_))


def story() -> bytes:
    """A story, two columns, a page that is a picture, one in German, and two to read on."""
    pages = [
        line(60, 720, "A Quiet Harbour", 20)
        + lines(
            60, 690,
            "The harbour was quiet that morning, and the old harbour-",
            "master drank his coffee in the small Café at the end of",
            "the pier. Nobody knew when the ferry would come.",
        )
        + lines(60, 620, "He waited for it all the same. The lamp was still on, and", "the wind had turned to the west.")
        + line(290, 30, "1"),
        b"".join(
            line(50, 700 - 15 * n, one) + line(320, 700 - 15 * n, other)
            for n, (one, other) in enumerate(
                [
                    ("The first column is read", "The second column stands"),
                    ("from its top to where it", "to the right of the first"),
                    ("ends, far down the page,", "and is read after it, for"),
                    ("before anything else is.", "that is how books are set."),
                ]
            )
        ),
        b"0.6 0.7 0.9 rg 100 200 400 400 re f\n",
        lines(
            60, 700,
            "Der Hafen war an diesem Morgen still, und niemand wusste, ob",
            "das Schiff noch kommen würde. Der alte Mann trank seinen",
            "Kaffee und sah auf das Meer.",
        ),
        lines(60, 700, "The ferry came in the end, and it was late. Nobody was angry."),
        # Long enough that the voice is still on it while the walk looks.
        lines(60, 700, *(f"This is sentence number {n} of the last page, and it says nothing new at all." for n in range(1, 31))),
    ]
    count = len(pages)
    kids = b" ".join(b"%d 0 R" % (10 + n) for n in range(count))
    parts = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Count %d/Kids[%s]>>" % (count, kids),
        3: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
    }
    for n, stream in enumerate(pages):
        parts[10 + n] = (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Resources<</Font<</F 3 0 R>>>>/Contents %d 0 R>>" % (10 + count + n)
        )
        parts[10 + count + n] = b"<</Length %d>>stream\n%s\nendstream" % (len(stream), stream)
    body, places = b"%PDF-1.4\n", {}
    for number in sorted(parts):
        places[number] = len(body)
        body += b"%d 0 obj%sendobj\n" % (number, parts[number])
    start, last = len(body), max(parts) + 1
    body += b"xref\n0 %d\n0000000000 65535 f \n" % last
    for number in range(1, last):
        body += b"%010d 00000 n \n" % places[number] if number in places else b"0000000000 65535 f \n"
    return body + b"trailer<</Size %d/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF" % (last, start)


def shown(part: str) -> bool:
    return any(part in words(n) for n in nodes())


def over_selection(across: int, top: int) -> None:
    """Presses the system's bar over a selection. No dump of the screen has that bar in it (Android 17, 2027-01-01), so
    its buttons are pressed where they stand, in dp from the left: Copy at 48, Find in Document at 198."""
    time.sleep(1.5)
    shell(f"input tap {walk_pictures.dp(across)} {top - walk_pictures.dp(32)}")
    time.sleep(1)


def gives_words() -> bool:
    return int(shell("getprop ro.build.version.sdk")) >= 35


def box_of(page: int) -> tuple[int, int, int, int]:
    found = wait(f"page {page}", lambda: [n for n in nodes() if n.get("content-desc") == f"Page {page}"])[0]
    return tuple(map(int, re.findall(r"\d+", found.get("bounds"))))


def on_page(page: int, x: float, y: float) -> tuple[int, int]:
    """A place on a page, given as a PDF does, from its lower left. The page is as wide as the screen."""
    left, top, right, _ = box_of(page)
    scale = (right - left) / 600
    return round(left + x * scale), round(top + (800 - y) * scale)


def has_no_voice() -> bool:
    """Where the phone has nothing that speaks Ferry says so. Said of a phone that has an engine it is a fault."""
    time.sleep(2)
    if not shown("This Phone Has No Voice"):
        return False
    picture("09-no-voice")
    if "No services" not in shell("cmd package query-services --brief -a android.intent.action.TTS_SERVICE"):
        raise Stopped("Ferry says that there is no voice, and there is an engine for it")
    print("        skipped: this phone has no voice, and Ferry says so")
    tap("Cancel")
    return True


def media() -> str:
    """What the lock screen and headphones are told."""
    found = re.search(rf"Ferry {re.escape(walk.PACKAGE)}.*?(?=\n    \S+ \S+/|\Z)", shell("dumpsys media_session"), re.S)
    return found.group(0) if found else ""


def is_playing() -> bool:
    return "state=PLAYING" in media() or "state=3" in media()


def begin() -> None:
    gone = lambda: shell(f"rm -rf {walk_pdf.HOME} /sdcard/Ferry/Safe; ls -d {walk_pdf.HOME} /sdcard/Ferry/Safe 2>/dev/null").strip() == ""
    wait("the files of the last walk to go", gone)
    shell("settings put system accelerometer_rotation 0; settings put system user_rotation 0; cmd uimode night no")
    walk.fresh_install()
    shell(f"mkdir -p {walk_pdf.HOME}")
    put("story.pdf", story())
    walk.allow_files()


def opened() -> None:
    shell(f"am force-stop {walk.PACKAGE}")
    open_("story.pdf")
    see("Contents")


def find() -> None:
    """In capitals or not, without its accent, parted at the end of a line; and what is said of a page without words."""
    menu("Find in Document")
    time.sleep(1)
    for asked, found in (("HARBOURMASTER", "1 of 1"), ("cafe", "1 of 1"), ("harbour", "1 of 3"), ("zebra", "Not found")):
        walk.typed(asked)
        see(found)
        shell("input keyevent MOVE_END" + " DEL" * 20)
    walk.typed("harbourmaster")
    see("1 of 1")
    wait("the page without words to be said", lambda: shown("1 page has no text that can be searched"))
    notice = wait("where it is said", lambda: [n for n in nodes() if "no text that can be searched" in words(n)])[0]
    if "mInputShown=true" in shell("dumpsys input_method") and int(re.findall(r"\d+", notice.get("bounds"))[3]) > size()[1] * 0.68:
        raise Stopped("it is said under the keyboard")
    picture("01-found")
    tap("Close")
    see("Contents")


def select() -> None:
    """A long press takes a word, a handle takes more, and the system's bar has Ferry's buttons too."""
    x, y = on_page(1, 92, 693)
    shell(f"input swipe {x} {y} {x} {y} 900")
    time.sleep(1.5)
    picture("02-selected")
    # The right handle hangs under the end of the word.
    d = walk_pictures.dp(11)
    ex, ey = on_page(1, 126, 687)
    tx, ty = on_page(1, 255, 687)
    shell(f"input swipe {ex + d} {ey + d} {tx + d} {ty + d} 800")
    time.sleep(1.5)
    picture("03-more-selected")
    top = on_page(1, 0, 701)[1]
    over_selection(48, top)
    menu("Find in Document")
    time.sleep(1)
    shell("input keycombination KEYCODE_CTRL_LEFT KEYCODE_V")
    field = wait("what was copied", lambda: [n for n in nodes() if "EditText" in n.get("class", "") and n.get("text")])[0]
    if not field.get("text").startswith("harbour was quiet that"):
        raise Stopped(f"copied was “{field.get('text')}”")
    tap("Close")
    see("Contents")
    shell(f"input swipe {x} {y} {x} {y} 900")
    over_selection(198, top)
    see("1 of 3")
    tap("Close")
    see("Contents")


def column() -> None:
    """Two taps fill the width with the column, and two more show the whole page."""
    choose("One Page")
    walk_pdf.swipe("left")
    time.sleep(1)
    x, y = on_page(2, 120, 680)
    walk_pdf.twice(x, y)
    time.sleep(2)
    picture("04-column")
    # Zoomed in, the page is cut off at the screen, and the words are as large as the column allows.
    row = wide_row()
    dark = [n for n in range(0, len(row), 4) if sum(row[n]) < 300]
    if not dark or dark[-1] - dark[0] < size()[0] * 0.75:
        raise Stopped(f"the column does not fill the width: {dark[:1]} to {dark[-1:]}")
    walk_pdf.twice(size()[0] // 2, size()[1] // 2)
    time.sleep(1.5)
    picture("05-whole-again")
    choose("Continuous Scroll")


def wide_row() -> list[tuple[int, int, int]]:
    """Each dot across the screen, the darkest of its column: where there is ink at all."""
    raw = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap"], capture_output=True, timeout=60).stdout
    width, height = int.from_bytes(raw[:4], "little"), int.from_bytes(raw[4:8], "little")
    data = raw[len(raw) - width * height * 4 :]
    rows = range(height // 6, height * 5 // 6, 2)
    return [min((tuple(data[(y * width + x) * 4 : (y * width + x) * 4 + 3]) for y in rows), key=sum) for x in range(width)]


def as_text() -> None:
    """Its words without the page, in a size of one's own, and the same when it is opened again."""
    choose("Show as Text")
    # It begins at the page one was on.
    for _ in range(4):
        if shown("A Quiet Harbour"):
            break
        walk_pdf.swipe("down")
        time.sleep(0.5)
    see("A Quiet Harbour")
    if not shown("the old harbourmaster drank his coffee in the small Café at the end of the pier."):
        raise Stopped("the lines were not put together")
    picture("06-as-text")
    press(walk.top_button("Reading Options"))
    see("100 %")
    for _ in range(3):
        press(see("Larger Text"))
    see("130 %")
    walk.go_back()
    picture("07-larger")
    choose("Black")
    picture("07-black")
    choose("White")
    opened()
    see("A Quiet Harbour")
    # Drawn line by line, left and right in turn, and read one column after the other.
    see("The first column is read from its top to where it ends, far down the page, before anything else is.")
    wide, high = size()
    for _ in range(16):
        if shown("It may be a picture."):
            break
        # Slowly, or it flies past the page, which is short.
        shell(f"input swipe {wide // 2} {high * 6 // 10} {wide // 2} {high * 4 // 10} 900")
        time.sleep(0.7)
    see("There is no text on this page. It may be a picture.")
    picture("08-no-text")
    press(see("Show the Page"))
    walk_pdf.at("Page 3 of 6")


def aloud() -> None:
    """Sentence by sentence, over the page that is a picture, and on with the screen locked."""
    for _ in range(4):
        if shown("Page 1"):
            break
        walk_pdf.swipe("down")
    shell("logcat -c")
    menu("Read Aloud")
    if has_no_voice():
        return
    see("Pause")
    wait("the media session", is_playing)
    picture("09-aloud")
    if "story.pdf" not in media():
        raise Stopped(f"the lock screen does not name the document: {media()[:600]}")
    # By the lock screen's own buttons, with the screen off.
    shell("input keyevent POWER")
    time.sleep(1)
    shell("cmd media_session dispatch pause")
    wait("the headphones' button to pause it", lambda: not is_playing())
    shell("cmd media_session dispatch play")
    wait("it to go on from there", is_playing)
    for _ in range(3):
        shell("cmd media_session dispatch next")
        time.sleep(1.5)
    if not is_playing():
        raise Stopped("it stopped with the screen off")
    if "mediaPlayback" not in shell(f"dumpsys activity services {walk.PACKAGE}") and "types=0x00000002" not in shell(
        f"dumpsys activity services {walk.PACKAGE}"
    ):
        raise Stopped("no service holds Ferry while it reads")
    time.sleep(12)
    if not is_playing():
        raise Stopped("it did not go on by itself with the screen off")
    shell("cmd media_session dispatch pause")
    wait("the pause", lambda: not is_playing())
    shell("input keyevent WAKEUP; wm dismiss-keyguard")
    time.sleep(1)
    see("Read On")
    if shown("Page 1 of 6"):
        raise Stopped("the pages did not turn while the screen was off")
    picture("10-after-the-lock")
    press(see("Sleep Timer"))
    tap("10 Minutes")
    press(see("Speed"))
    tap("1.5×")
    press(see("Read On"))
    wait("it to go on", is_playing)
    press(see("Stop Reading Aloud"))
    wait("the buttons of the lock screen to go", lambda: not media())
    # Only one of the two moves the pages.
    menu("Read Aloud")
    wait("it to speak", is_playing)
    choose("Scroll by Itself")
    see("Stop Scrolling")
    wait("the voice to end as the page moves by itself", lambda: not media())
    menu("Read Aloud")
    wait("it to speak", is_playing)
    wait("the page to stay", lambda: (now := nodes()) and not any(words(n) in ("Stop Scrolling", "Scroll On") for n in now))
    picture("16-foot")
    press(see("Stop Reading Aloud"))
    wait("the buttons of the lock screen to go", lambda: not media())
    if any(words(n) == "Pause" for n in nodes()):
        raise Stopped("its buttons are still there")


def looks() -> None:
    """Dark, on its side, and with the largest text: pictures to look at, and the buttons must all be there."""
    try:
        shell("cmd uimode night yes; settings put system font_scale 2.0")
        opened()
        menu("Read Aloud")
        if has_no_voice():
            return
        for button in ("Speed", "Pause", "Sleep Timer", "Stop Reading Aloud"):
            see(button)
        picture("12-dark-large")
        shell("settings put system user_rotation 1")
        time.sleep(3)
        see("Pause")
        picture("13-sideways-large")
        press(see("Stop Reading Aloud"))
        choose("Show as Text")
        time.sleep(1)
        picture("14-text-sideways")
        shell("settings put system user_rotation 0")
        time.sleep(3)
        picture("15-text-dark-large")
        choose("Show as Text")
    finally:
        shell("cmd uimode night no; settings put system font_scale 1.0; settings put system user_rotation 0")


def leaving() -> None:
    """Home leaves Ferry and not the document; going back ends it."""
    menu("Read Aloud")
    if has_no_voice():
        return
    wait("it to speak", is_playing)
    shell("input keyevent HOME")
    time.sleep(4)
    if not is_playing():
        raise Stopped("it stopped as Ferry was left")
    walk.launch()
    see("Pause")
    bars_back()
    walk.go_back()
    wait("it to end with the document", lambda: not media())


def in_a_vault() -> None:
    """The lock screen says only Ferry, and the vault that locks ends it."""
    walk.locations()
    tap("Add Location")
    walk.reach("New Vault")
    walk.fill("Name", "Safe")
    walk.fill("Password", "walk-the-plank")
    walk.fill("Password again", "walk-the-plank")
    walk.reach("Create Vault")
    walk.reach("Open Vault")
    see("Safe")
    open_("")
    walk.button_of("story.pdf", "More")
    tap("Copy To…")
    walk.all_places()
    walk.reach("Safe")
    tap("Copy Here")
    wait("the copy in the vault", lambda: shell("find /sdcard/Ferry/Safe/d -name '*.c9r' ! -name dirid.c9r -type f").strip())
    walk.tab("Browse")
    walk.reach("Safe")
    walk.reach("story.pdf")
    wait("the document", lambda: shown("Page 1"))
    menu("Read Aloud")
    if has_no_voice():
        return
    wait("it to speak", is_playing)
    if "story" in media():
        raise Stopped("the lock screen names a file in a vault")
    menu("Show Two Panes")
    press(see("Back", last=True))
    walk.button_of("Safe", "More")
    tap("Lock")
    wait("it to end with the vault", lambda: not media())
    picture("11-vault-locked")


def main() -> int:
    if shell("getprop ro.boot.qemu").strip() != "1":
        print(f"ferry: {walk.SERIAL} is not an emulator, and this walk deletes files", file=sys.stderr)
        return 2
    os.makedirs(PICTURES, exist_ok=True)
    if not gives_words():
        print("    skipped: this Android may not say what the words of a PDF are (SPEC §20.5)")
    steps = [find, select, column, as_text, aloud, looks, leaving, in_a_vault]
    only = [name for name in os.environ.get("ONLY", "").split(",") if name]
    if only:
        steps = [step for step in steps if step.__name__ in only]
    if not os.environ.get("RESUMED"):
        begin()
    stopped = []
    # Each step opens the document for itself, so that one that stops does not hide what the next ones find.
    for step in steps:
        name = step.__name__
        print(f"    {name.replace('_', ' ')}", flush=True)
        try:
            opened()
            step()
        except (Stopped, subprocess.TimeoutExpired, ValueError) as error:
            shell("input keyevent WAKEUP; wm dismiss-keyguard")
            picture(f"failed-{name}")
            crash = walk.adb("logcat", "-d", "-b", "crash", "-t", "60")
            if walk.PACKAGE in crash:
                print(crash, file=sys.stderr)
            stopped.append(name)
            print(f"ferry: the walk stopped at {name}: {error}. The screen: {PICTURES}/failed-{name}.png", file=sys.stderr)
    if stopped:
        print(f"ferry: {len(steps) - len(stopped)} of {len(steps)} steps went well; not {', '.join(stopped)}", file=sys.stderr)
        return 1
    print(f"    walked: Android {shell('getprop ro.build.version.release').strip()}. The pictures are in {PICTURES}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
