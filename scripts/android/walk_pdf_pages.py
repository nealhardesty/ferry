#!/usr/bin/env python3
"""Pages are taken out of a PDF: saved, printed and copied (SPEC §22.10).

    walk_pdf_pages.py SERIAL APK PACKAGE FAILED.png PICTURES

A fresh install in an emulator, with documents made by walk_pdf.py; no server and no account. What was saved is
opened in Ferry again, and told by the colours of its pages. It uninstalls PACKAGE. ONLY=copied,locked does the
beginning and then those steps.
"""

from __future__ import annotations

import hashlib
import os
import subprocess
import sys
import time

import walk
import walk_pdf
from walk import Stopped, nodes, press, see, shell, tap, wait, words
from walk_pdf import HOME, PASSWORD, PICTURES, at, document, is_page, looks, menu, open_, picture, put, swipe

TAKE = "Save or Print Pages"


def pages_field():
    """The first field of the sheet; the other is the name's."""
    return wait("the field for pages", lambda: [n for n in nodes() if "EditText" in n.get("class", "")])[0]


def choose(text: str) -> None:
    """What is typed takes the place of what is there."""
    press(pages_field())
    time.sleep(0.5)
    walk.typed(text)
    if "mInputShown=true" in shell("dumpsys input_method"):
        shell("input keyevent BACK")
    time.sleep(0.5)


def is_on(words_: str) -> bool:
    """A button's words are in the button, which is the one that can be pressed."""
    for node in nodes():
        if node.get("clickable") == "true" and any(words(n) == words_ for n in node.iter()):
            return node.get("enabled") == "true"
    return False


def scrolled(text: str) -> None:
    wide, high = walk_pdf.size()
    for _ in range(4):
        if any(words(n) == text for n in nodes()):
            return
        shell(f"input swipe {wide // 2} {high * 3 // 4} {wide // 2} {high // 2} 300")
        time.sleep(0.5)
    see(text)


def begin() -> None:
    gone = lambda: shell(f"rm -rf {HOME} /sdcard/Ferry/Safe; ls -d {HOME} /sdcard/Ferry/Safe 2>/dev/null").strip() == ""
    wait("the files of the last walk to go", gone)
    shell("settings put system accelerometer_rotation 0; settings put system user_rotation 0; cmd uimode night no")
    walk.fresh_install()
    # Just after a folder went, Android's shared storage may still refuse it.
    wait("the folder for the documents", lambda: shell(f"mkdir -p {HOME}; ls -d {HOME} 2>/dev/null").strip() == HOME)
    put("book.pdf", document())
    put("locked.pdf", document(5, PASSWORD))
    wait("the documents", lambda: len(shell(f"ls {HOME}").split()) == 2)
    walk.allow_files()


def pulled(name: str) -> bytes:
    command = ["adb", "-s", walk.SERIAL, "exec-out", f"cat '{HOME}/{name}'"]
    return subprocess.run(command, capture_output=True, check=True, timeout=60).stdout


def saved() -> None:
    """Pages 1, 5 and 3: the link on the first leads to the second now."""
    open_("book.pdf")
    at("Page 1 of 12")
    menu(TAKE)
    see("Pages from 1 to 12, for example 3, 8–12.")
    see("book p1")
    picture("01-sheet")
    choose("13")
    if is_on("Save as a New PDF"):
        raise Stopped("a page that is not there can be saved")
    choose("1,5,3")
    see("book p1–3")
    scrolled("Save as a New PDF")
    tap("Save as a New PDF")
    see("Saved as “book p1–3.pdf”")
    picture("02-saved")
    if b"/Count 3" not in pulled("book p1–3.pdf"):
        raise Stopped("the new document does not have three pages")


def taken() -> None:
    """The same once more: refused, and the file there stays as it was."""
    before = hashlib.sha256(pulled("book p1–3.pdf")).digest()
    choose("1,2,3")
    scrolled("Save as a New PDF")
    tap("Save as a New PDF")
    see("Something with that name is already there.")
    picture("03-taken")
    if hashlib.sha256(pulled("book p1–3.pdf")).digest() != before:
        raise Stopped("the file that was there is another now")


def copied() -> None:
    choose("4")
    scrolled("Copy as a Picture")
    tap("Copy as a Picture")
    see("Copied")
    picture("04-copied")
    made = shell(f"run-as {walk.PACKAGE} ls -l cache/ops/pages").strip()
    if "page.png" not in made:
        raise Stopped(f"there is no picture to paste: {made}")
    choose("4-5")
    if is_on("Copy as a Picture"):
        raise Stopped("two pages can be copied as one picture")


def printed() -> None:
    """The system shows the pages it is to print."""
    scrolled("Print…")
    tap("Print…")
    wait("the system's sheet", lambda: "printspooler" in shell("dumpsys activity activities | grep -m1 ' ResumedActivity:'"))
    wait("the pages in it", lambda: [n for n in nodes() if words(n).startswith("Page 1 of 2")])
    picture("05-print")
    walk.go_back()
    wait("Ferry", lambda: walk.PACKAGE in shell("dumpsys activity activities | grep -m1 ' ResumedActivity:'"))
    left = lambda: ".pdf" not in shell(f"run-as {walk.PACKAGE} ls cache/ops/pages")
    wait("the pages that were made for it to go", left)
    walk.go_back()


def read_again() -> None:
    """What was saved, in Ferry itself."""
    open_("book p1–3.pdf")
    at("Page 1 of 3")
    looks("One Page")
    is_page(1)
    swipe("left")
    at("Page 2 of 3")
    is_page(5)
    swipe("left")
    at("Page 3 of 3")
    is_page(3)
    swipe("right")
    swipe("right")
    at("Page 1 of 3")
    x, y = walk_pdf.page_point(300, 600)
    shell(f"input tap {x} {y}")
    at("Page 2 of 3")
    picture("06-link")


def locked() -> None:
    """Of a document with a password the new one opens without, and that is said."""
    open_("locked.pdf")
    wait("the question", lambda: [n for n in nodes() if words(n) in ("Enter Password", "This PDF asks for a password")])
    if int(shell("getprop ro.build.version.sdk")) < 35 and not any(words(n) == "Password" for n in nodes()):
        print("        skipped: this Android cannot open a PDF with a password")
        return
    walk.typed(PASSWORD)
    tap("Open")
    at("Page 1 of 5")
    menu(TAKE)
    choose("2")
    scrolled("The document you are reading is not changed. The new one opens without a password.")
    tap("Save as a New PDF")
    see("Saved as “locked p2.pdf”")
    picture("07-password")
    walk.go_back()
    open_("locked p2.pdf")
    see("Page 1")


def in_a_vault() -> None:
    """Saved in the vault, or in the folder that the other pane shows."""
    walk.launch()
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
    walk.reach("Open Vault")
    see("Safe")
    open_("")
    walk.button_of("book.pdf", "More")
    tap("Copy To…")
    walk.all_places()
    walk.reach("Safe")
    tap("Copy Here")
    # The backup of a folder's ID is no file of the person's.
    inside = lambda: shell("find /sdcard/Ferry/Safe/d -name '*.c9r' ! -name dirid.c9r -type f").split()
    wait("the copy in the vault", lambda: len(inside()) == 1)
    walk.tab("Browse")
    walk.reach("Safe")
    walk.reach("book.pdf")
    at("Page 1 of 12")
    # Pages that are made in a file are made in this folder, which is made for them.
    shell(f"run-as {walk.PACKAGE} rm -rf cache/ops/pages")
    menu(TAKE)
    choose("2")
    scrolled("Save as a New PDF")
    tap("Save as a New PDF")
    see("Saved as “book p2.pdf”")
    wait("the new file in the vault", lambda: len(inside()) == 2)
    picture("08-vault")
    walk.go_back()
    menu("Show Two Panes")
    press(see("Back", last=True))
    wide, high = walk_pdf.size()
    for part in ("This Phone", "Ferry", "Reading"):
        # The lower of two panes shows a few rows.
        for _ in range(8):
            if any(words(n) == part for n in nodes()):
                break
            shell(f"input swipe {wide // 2} {high * 85 // 100} {wide // 2} {high * 65 // 100} 500")
            time.sleep(0.7)
        press(see(part, last=True))
        time.sleep(1)
    menu(TAKE)
    choose("3")
    scrolled("Beside the document")
    tap("Reading", last=True)
    picture("09-other-pane")
    scrolled("Save as a New PDF")
    tap("Save as a New PDF")
    see("Saved as “book p3.pdf”")
    if b"/Count 1" not in pulled("book p3.pdf"):
        raise Stopped("the page is not in the other pane's folder")
    if "pages" in (left := shell(f"run-as {walk.PACKAGE} ls cache/ops")):
        raise Stopped(f"pages of the vault were a file on the way: {left}")


def main() -> int:
    if shell("getprop ro.boot.qemu").strip() != "1":
        print(f"ferry: {walk.SERIAL} is not an emulator, and this walk deletes files", file=sys.stderr)
        return 2
    os.makedirs(PICTURES, exist_ok=True)
    steps = [saved, taken, copied, printed, read_again, locked, in_a_vault]
    only = [name for name in os.environ.get("ONLY", "").split(",") if name]
    if only:
        steps = [step for step in steps if step.__name__ in only]
    if not os.environ.get("RESUMED"):
        steps = [begin, *steps]
    for step in steps:
        print(f"    {step.__name__.replace('_', ' ')}", flush=True)
        try:
            step()
        except (Stopped, subprocess.SubprocessError, ValueError) as error:
            picture("failed")
            crash = walk.adb("logcat", "-d", "-b", "crash", "-t", "60")
            if walk.PACKAGE in crash:
                print(crash, file=sys.stderr)
            print(f"ferry: the walk stopped at {step.__name__}: {error}. The screen: {PICTURES}/failed.png", file=sys.stderr)
            return 1
    print(f"    walked: Android {shell('getprop ro.build.version.release').strip()}. The pictures are in {PICTURES}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
