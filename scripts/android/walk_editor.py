#!/usr/bin/env python3
"""The text editor (SPEC §22.2): typing, saving byte for byte, a file changed underneath, a draft after Ferry was
ended, a server, and a vault that locks in the middle and leaves no word of it in Ferry's storage.

    walk_editor.py SERIAL APK PACKAGE FAILED.png PICTURES

A fresh install in an emulator, with files made here. The step "server" needs `make stores-up`. ONLY=<steps>,
with commas, does some of them. The helpers are walk.py's. It uninstalls PACKAGE first.
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
import time

import walk
from walk import Stopped, nodes, press, reach, see, shell, tap, wait, words

PICTURES = sys.argv[5]
HOME = "/sdcard/Ferry/Text"
VAULT = "/sdcard/Ferry/TextVault"
PHONE = "wm size 1080x2400; wm density 420"  # as a phone, also on an emulator of a foldable
SECRET = "harbourmastersecret"
CODE = """// How far a ferry goes.
use std::collections::HashMap;

pub struct Crossing<'a> {
    name: &'a str,
    minutes: u32,
}

/* Every crossing
   of the day. */
fn longest(all: &[Crossing]) -> Option<u32> {
    let mut seen: HashMap<&str, u32> = HashMap::new();
    for one in all {
        *seen.entry(one.name).or_insert(0) += one.minutes * 2;
    }
    println!("{} crossings\\n", all.len());
    seen.values().copied().max()
}
"""


def put(name: str, content: bytes) -> None:
    """A file on the phone. On a busy computer `exec-in` can end before all of it is there: then it is sent again."""

    def sent() -> bool:
        subprocess.run(["adb", "-s", walk.SERIAL, "exec-in", "cat >/sdcard/new.bin"], input=content, check=True, timeout=60)
        time.sleep(0.2)
        return shell("stat -c %s /sdcard/new.bin").strip() == str(len(content))

    wait(f"all of {name}", sent)
    shell(f"mkdir -p '{os.path.dirname(f'{HOME}/{name}')}'; mv /sdcard/new.bin '{HOME}/{name}'")


def content(name: str) -> bytes:
    done = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", f"cat '{HOME}/{name}'"], capture_output=True, timeout=60)
    return done.stdout


def picture(name: str) -> None:
    time.sleep(1)
    shot = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap", "-p"], capture_output=True)
    with open(os.path.join(PICTURES, f"{name}.png"), "wb") as file:
        file.write(shot.stdout)


def must(what: str, found, wanted) -> None:
    if found != wanted:
        raise Stopped(f"{what}: {found!r}, and not {wanted!r}")


def texts() -> list[str]:
    """What the editors show, as TalkBack is told."""
    shown = [n for n in nodes() if n.get("resource-id", "").endswith("ferry-text") or "EditText" in n.get("class", "")]
    return [n.get("text", "") for n in shown]


def text() -> str:
    return (texts() or [""])[-1]


def shows(part: str) -> None:
    wait(f"“{part}” in the text", lambda: part in text())


def keys(*names: str) -> None:
    shell("input keyevent " + " ".join(names))


def ctrl(letter: str) -> None:
    shell(f"input keycombination 113 {29 + ord(letter) - ord('a')}")
    time.sleep(0.7)


def write(line: str) -> None:
    """At the end of the text. A busy emulator loses keys, so what is there is read back."""
    shell("input keycombination 113 123")  # Ctrl End
    for _ in range(4):
        shell(f"input text {line}")
        time.sleep(0.5)
        if line in text():
            return
        keys(*["DEL"] * len(line))
    raise Stopped(f"“{line}” cannot be typed")


def box(node) -> tuple[int, ...]:
    return tuple(map(int, re.findall(r"\d+", node.get("bounds", ""))))


def enabled(name: str) -> bool:
    """Whether a button can be pressed. It is the button around its words or picture that says so."""
    shown = nodes()
    for node in (n for n in shown if words(n) == name):
        left, top, right, bottom = box(node)
        around = [n for n in shown if n.get("clickable") == "true" and n.get("enabled") == "false"]
        off = any(a <= left and b <= top and c >= right and d >= bottom for a, b, c, d in map(box, around))
        return node.get("enabled") == "true" and not off
    return False


def save() -> None:
    tap("Save")


def saved(name: str, wanted: bytes) -> None:
    wait(f"{name} as it was typed", lambda: content(name) == wanted)


def top(name: str) -> None:
    see(name)
    press(walk.top_button(name))


def menu(entry: str) -> None:
    top("More")
    chosen(entry)


def chosen(entry: str) -> None:
    for _ in range(8):
        found = [n for n in nodes() if words(n) == entry]
        if found:
            return press(found[0])
        shell("input swipe 800 1300 800 800 300")
    raise Stopped(f"“{entry}” is not in the menu")


def begin() -> None:
    shell(PHONE)
    wait("the files of the last walk to go", lambda: shell(f"rm -rf {HOME} {VAULT}; ls -d {HOME} {VAULT} 2>/dev/null").strip() == "")
    walk.fresh_install()
    put("crossing.rs", CODE.encode())
    put("letter.txt", "Dear harbour master,\r\n".encode("utf-16"))
    put("latin.txt", "Fähre\r".encode("latin-1"))
    put("read me.md", b"# The Ferry\n\nIt is **late**.\n\n```rust\nfn main() {}\n```\n")
    put("sign.svg", b'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 90 90"><circle cx="45" cy="45" r="40" fill="teal"/></svg>\n')
    put("long.log", b"".join(b"%07d the ferry left\n" % n for n in range(240_000)))
    put("one line.json", b'{"all":[' + b",".join(b'{"n":%d}' % n for n in range(90_000)) + b"]}")
    put("other.txt", b"The other.\n")
    walk.allow_files()
    home()


def home() -> None:
    walk.launch()
    walk.locations()
    for part in ("This Phone", "Ferry", "Text"):
        reach(part)
    see("crossing.rs")


def reading() -> None:
    reach("crossing.rs")
    shows("fn longest")
    must("Edit is offered", enabled("Edit"), True)
    shell("input text zzz")
    must("nothing is typed while it is only read", content("crossing.rs"), CODE.encode())
    picture("01-code")
    tap("Edit")
    see("Hide Keyboard")
    picture("02-editing")
    write("//end")
    see("Not saved yet")
    save()
    saved("crossing.rs", CODE.encode() + b"//end")
    wait("nothing left to save", lambda: not enabled("Save"))
    must("nothing beside it", [n for n in shell(f"ls -a {HOME}").split() if "crossing" in n], ["crossing.rs"])


def typing() -> None:
    """The row of keys, pairs, Enter with its indent, Undo; all of it by the bytes on the disk."""
    shell("input keycombination 113 123")
    keys("ENTER")
    shell("input text if")
    tap("Opening brace")
    keys("ENTER")
    time.sleep(1)
    ctrl("s")
    saved("crossing.rs", CODE.encode() + b"//end\nif{\n    \n}")
    tap("Undo")
    tap("Undo")
    tap("Redo")
    menu("Revert to Saved")
    menu("Stop Editing")
    see("Edit")


def find() -> None:
    ctrl("f")
    walk.typed("one")
    see("1 of 3")
    picture("03-find")
    keys("ENTER")
    see("2 of 3")
    keys("ESCAPE")
    see("Edit")
    menu("Go to Line…")
    walk.typed("10")
    tap("Go")
    picture("04-line")
    tap("Edit")
    menu("Find and Replace")
    walk.typed("crossings")
    press(see("Replace with"))
    walk.typed("trips")
    wait("something to replace", lambda: enabled("Replace All"))
    tap("Replace All")
    tap("Close")
    ctrl("s")
    wait("the other word on the disk", lambda: b"trips" in content("crossing.rs") and b"crossings" not in content("crossing.rs"))
    walk.go_back()
    if "crossing.rs" not in [words(n) for n in nodes()] or enabled("Save"):
        walk.go_back()
    see("letter.txt")


def encodings() -> None:
    reach("letter.txt")
    shows("harbour master")
    tap("Edit")
    write("late")
    save()
    saved("letter.txt", "Dear harbour master,\r\nlate".encode("utf-16"))
    leave()
    reach("latin.txt")
    shows("Fähre")
    tap("Edit")
    write("x")
    save()
    saved("latin.txt", "Fähre\rx".encode("latin-1"))
    leave()


def leave() -> None:
    """Back, past the keyboard, to the folder."""
    for _ in range(3):
        if any(words(n) == "other.txt" for n in nodes()) and any(words(n) == "latin.txt" for n in nodes()):
            return
        walk.go_back()
    see("other.txt")


def underneath() -> None:
    reach("other.txt")
    shows("The other.")
    tap("Edit")
    write("mine")
    put("other.txt", b"Theirs now.\n")
    save()
    see("changed while you were editing", part=True)
    picture("05-changed")
    tap("Keep Both")
    see("Saved beside the original as", part=True)
    must("theirs", content("other.txt"), b"Theirs now.\n")
    copy = [n for n in shell(f"ls {HOME}").splitlines() if n.startswith("other (")]
    must("one copy", len(copy), 1)
    must("the copy", content(copy[0]), b"The other.\nmine")
    picture("06-copy")
    tap("OK")
    write("more")
    walk.go_back()
    if not any(words(n).startswith("Save changes to") for n in nodes()):
        walk.go_back()
    see("Save changes to", part=True)
    picture("07-leave")
    tap("Keep Editing")
    shows("minemore")
    for _ in range(2):
        if not any(words(n).startswith("Save changes to") for n in nodes()):
            walk.go_back()
    tap("Save")
    see("latin.txt")
    must("the copy, saved on the way out", content(copy[0]), b"The other.\nminemore")


def draft() -> None:
    reach("other.txt")
    shows("Theirs now.")
    tap("Edit")
    write("almostlost")
    time.sleep(2.5)
    shell(f"am force-stop {walk.PACKAGE}")
    must("the file", content("other.txt"), b"Theirs now.\n")
    walk.launch()
    see("Unsaved changes to “other.txt”")
    picture("08-launch")
    tap("Open")
    shows("almostlost")
    save()
    saved("other.txt", b"Theirs now.\nalmostlost")
    walk.go_back()
    shell(f"am force-stop {walk.PACKAGE}")
    home()
    if any("Unsaved changes" in words(n) for n in nodes()):
        raise Stopped("a draft that was saved is offered again")


def previews() -> None:
    reach("read me.md")
    see("Preview")
    picture("09-markdown")
    tap("Source")
    shows("# The Ferry")
    picture("10-source")
    leave()
    reach("sign.svg")
    see("Source")
    time.sleep(2)
    picture("11-svg")
    leave()


def large() -> None:
    reach("long.log")
    see("Too large to edit · Page 1 of", part=True)
    must("Edit", enabled("Edit"), False)
    tap("Next Page")
    see("Page 2 of", part=True)
    picture("12-pages")
    leave()
    reach("one line.json")
    shows('{"all":[')
    picture("13-one-line")
    began = content("one line.json")
    tap("Edit")
    # Its end is beyond what is read aloud, so only the bytes tell, and a key sent too early cannot be sent again.
    see("Hide Keyboard")
    time.sleep(2)
    shell("input keycombination 113 123; input text x")
    wait("something to save", lambda: enabled("Save"))
    save()
    saved("one line.json", began + b"x")
    leave()


def made() -> None:
    top("More")
    chosen("New Text File")
    tap("Create")
    see("Hide Keyboard")
    write("fresh")
    ctrl("s")
    saved("Untitled.txt", b"fresh")
    leave()
    walk.button_of("Untitled.txt", "More")
    chosen("Edit")
    see("Undo")
    leave()
    walk.button_of("long.log", "More")
    see("Too large to edit")
    picture("14-menu")
    keys("BACK")


def pdf() -> bytes:
    """One empty page."""
    body, places = b"%PDF-1.4\n", []
    for number, what in enumerate((
        b"<</Type/Catalog/Pages 2 0 R>>",
        b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 400]>>",
    ), 1):
        places.append(len(body))
        body += b"%d 0 obj%sendobj\n" % (number, what)
    table = b"".join(b"%010d 00000 n \n" % at for at in places)
    return body + b"xref\n0 4\n0000000000 65535 f \n" + table + b"trailer<</Size 4/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF" % len(body)


def notes() -> None:
    """Notes on a PDF open beside it, ready to be typed in, in a file with its name."""
    put("timetable.pdf", pdf())
    home()
    reach("timetable.pdf")
    menu("Notes Beside It")
    see("Hide Keyboard")
    shows("# timetable")
    write("late")
    picture("17-notes")
    ctrl("s")
    saved("timetable notes.md", b"# timetable\n\nlate")
    one_pane()


def server() -> None:
    walk.server(f"mkdir -p {walk.SHARE}; echo far >{walk.SHARE}/far.txt; chown -R ferry {walk.SHARE}")
    try:
        walk.locations()
        walk.add_server()
        reach(walk.NAME)
        reach("far.txt")
        shows("far")
        tap("Edit")
        write("away")
        save()
        wait("the text on the server", lambda: walk.server(f"cat {walk.SHARE}/far.txt") == "far\naway")
        write("2")
        walk.server(f"echo changed-there >{walk.SHARE}/far.txt")
        save()
        see("changed while you were editing", part=True)
        tap("Replace Their Version")
        wait("mine on the server", lambda: walk.server(f"cat {walk.SHARE}/far.txt") == "far\naway2")
        must("nothing else there", walk.server(f"ls -A {walk.SHARE}").split(), ["far.txt"])
    finally:
        walk.server(f"rm -rf {walk.SHARE}")


def vault() -> None:
    walk.locations()
    tap("Add Location")
    reach("New Vault")
    walk.fill("Name", "TextVault")
    walk.fill("Password", "walk-the-plank")
    walk.fill("Password again", "walk-the-plank")
    reach("Create Vault")
    reach("Open Vault")
    see("TextVault")
    see("New Folder")
    top("More")
    chosen("New Text File")
    tap("Create")
    see("Undo")
    write(SECRET)
    time.sleep(3)  # longer than a draft waits
    picture("15-vault")
    # Out of the way, as when one looks something up: Ferry keeps what was typed, and only in memory.
    keys("HOME")
    time.sleep(1)
    nowhere("with the vault open")
    walk.launch()
    shows(SECRET)
    locked_from_browse()
    nowhere("after it locked")
    see("TextVault")
    tap("TextVault")
    see("A file in it has unsaved changes. They are kept until Ferry is closed.")
    picture("16-locked")
    tap("Unlock")
    walk.fill("Password", "walk-the-plank")
    tap("Unlock")
    reach("Untitled.txt")
    shows(SECRET)
    save()
    wait("it is saved", lambda: not enabled("Save"))
    nowhere("after it was saved")
    shell(f"am force-stop {walk.PACKAGE}")
    nowhere("after Ferry was ended")
    walk.launch()
    time.sleep(3)
    if any("Unsaved changes" in words(n) for n in nodes()):
        raise Stopped("something of the vault is offered at launch")
    one_pane()


def locked_from_browse() -> None:
    """Leaving keeps the text open behind the folder, where the list of locations can lock the vault."""
    for _ in range(3):
        if any(words(n).startswith("Save changes to") for n in nodes()):
            break
        walk.go_back()
    tap("Keep Editing")
    # Lock All is in the list of locations, in a pane of its own.
    menu("Show Two Panes")
    locations_beside()
    walk.button_of("TextVault", "More")
    tap("Lock")
    see("Locked")


def locations_beside() -> None:
    """The list of locations, in the pane that has just opened."""
    time.sleep(1)
    for _ in range(6):
        if any(words(n) == "Add Location" for n in nodes()):
            return
        press(see("Back", last=True))
        time.sleep(1)
    raise Stopped("the second pane has no list of locations")


def one_pane() -> None:
    """The second pane is there again after a start, and Back in it would leave Ferry."""
    shell(f"am force-stop {walk.PACKAGE}")
    shell(f"{PHONE}; wm size 2560x1600; wm density 320")
    walk.launch()
    time.sleep(3)
    if any(words(n) == "Show One Pane" for n in nodes()):
        tap("Show One Pane")
    shell(PHONE)
    time.sleep(2)


def forms() -> None:
    """Typing in the dark, with the largest letters, on a phone on its side, on a tablet, and in two panes."""
    before = content("crossing.rs")  # the steps before this one have typed in it
    walk.launch()
    time.sleep(3)  # after the vault Ferry was only just started, and shows nothing yet
    walk.locations()
    for part in ("This Phone", "Ferry", "Text"):
        reach(part)
    reach("crossing.rs")
    see("Edit")
    shell("cmd uimode night yes")
    time.sleep(2)
    picture("20-dark")
    tap("Edit")
    write("//kept")
    picture("21-dark-editing")
    shell("settings put system font_scale 2.0")
    time.sleep(3)
    shows("//kept")
    picture("22-large-letters")
    shell("settings put system font_scale 1.0; cmd uimode night no; wm size 2400x1080")
    time.sleep(3)
    shows("//kept")
    tap("Edit") if enabled("Edit") else shell("input tap 1200 400")
    time.sleep(2)
    picture("23-on-its-side")
    shell("settings put system font_scale 2.0")
    time.sleep(3)
    picture("24-on-its-side-large")
    shell("settings put system font_scale 1.0; wm size 2560x1600; wm density 320")
    time.sleep(3)
    shows("//kept")
    picture("25-wide")
    menu("Show Two Panes")
    locations_beside()
    for part in ("This Phone", "Ferry", "Text", "crossing.rs"):
        press(see(part, last=True))
        time.sleep(1)
    # One text in both: the other pane has what was typed here and is in no file yet.
    wait("the text in both panes", lambda: len([t for t in texts() if "//kept" in t]) == 2)
    see("Being edited in the other pane")
    picture("26-two-panes")
    press(see("Edit", last=True))
    time.sleep(2)
    write("//both")
    wait("what is typed in one, in the other", lambda: len([t for t in texts() if "//both" in t]) == 2)
    picture("27-typed-in-one")
    ctrl("s")
    saved("crossing.rs", before + b"//kept//both")


def nowhere(when: str) -> None:
    if "not debuggable" in shell(f"run-as {walk.PACKAGE} true"):
        raise Stopped("this build does not let anybody into its storage: use the debug build")
    wide = SECRET.encode("utf-16-le")
    pattern = "".join(f"\\x{b:02x}" for b in wide)
    for place in (".", f"/sdcard/Android/data/{walk.PACKAGE}", HOME.rsplit("/", 1)[0]):
        who = f"run-as {walk.PACKAGE} " if place == "." else ""
        found = shell(f"{who}grep -rl {SECRET} {place} 2>/dev/null").strip()
        found += shell(f"{who}grep -rlaP '{pattern}' {place} 2>/dev/null").strip()
        if found:
            raise Stopped(f"{when}, the vault's text is in {found}")


STEPS = [reading, typing, find, encodings, underneath, draft, previews, large, made, notes, server, vault, forms]


def main() -> int:
    if shell("getprop ro.boot.qemu").strip() != "1":
        sys.stderr.write(f"error: {walk.SERIAL} is not an emulator, and this walk deletes files\n")
        return 2
    os.makedirs(PICTURES, exist_ok=True)
    only = [one for one in os.environ.get("ONLY", "").split(",") if one]
    step = begin
    try:
        began = time.time()
        for step in [begin] + [one for one in STEPS if not only or one.__name__ in only]:
            print(f"    {step.__name__}", flush=True)
            step()
        print(f"The editor works ({time.time() - began:.0f} s). Look at the pictures in {PICTURES}.")
        return 0
    except (Stopped, subprocess.SubprocessError) as stopped:
        picture("stopped")
        sys.stderr.write(f"error: {step.__name__}: {stopped}\n")
        seen = re.sub(r"\s+", " ", " | ".join(words(n) for n in nodes() if words(n)))
        sys.stderr.write(f"        on the screen: {seen[:1500]}\n")
        return 1
    finally:
        shell("wm size reset; wm density reset; cmd uimode night no; settings put system font_scale 1.0")


if __name__ == "__main__":
    sys.exit(main())
