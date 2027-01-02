#!/usr/bin/env python3
"""The first minutes with Ferry, on a fresh install, as a person has them.

    walk.py SERIAL APK PACKAGE FAILED.png

Allow files, add a server, sync a folder both ways, delete a file, close
Ferry, open it again. Then with Ferry closed and its process gone: a file
changed on the phone, a run that must stop and ask, and a restart of the phone.
LONG=1 adds a scheduled run with the phone asleep, which takes a quarter of an
hour, because that is the shortest schedule there is. The app is driven from outside, through the screen, so
any APK can be walked: the very file that is going to be released too, which
is shrunk and has no test code in it. What reached the server is read on the
server, the Samba container of `make stores-up` (its made-up account is in
scripts/stores/compose.yml); an emulator reaches it at 10.0.2.2. The part
about git, with a server of its own, is in walk_git.py, thumbnails are in
walk_pictures.py.

It uninstalls PACKAGE first. app.sh sees to it that SERIAL is an emulator.
Standard library only.
"""

from __future__ import annotations

import io
import os
import re
import signal
import struct
import subprocess
import sys
import threading
import time
import wave
import xml.etree.ElementTree as ET
import zlib

import walk_connections
import walk_folder
import walk_git
import walk_pictures

SERIAL, APK, PACKAGE, FAILED = sys.argv[1:5]
WAIT = int(os.environ.get("WAIT", 240))  # seconds: a busy computer is slow, not broken
# To go on after a stop, with the emulator as it was left: RESUME=<name>:<step>, and KEEP=1 the time before.
RESUME = os.environ.get("RESUME", "").partition(":")
# With the emulator's number: two walks begun in the same second would share a folder on the server, and one cleans up.
NAME = RESUME[0] or f"walk{int(time.time())}{SERIAL[-2:]}"
PHONE = f"/sdcard/Ferry/{NAME}"
SHARE = f"/shares/ferry/{NAME}"


class Stopped(Exception):
    """A step did not get where it should."""


# A walk that is ended from outside, by `timeout` or `kill`, still puts back what it changed: its `finally` parts run.
signal.signal(signal.SIGTERM, lambda *_: sys.exit("the walk was ended from outside"))


def adb(*args: str) -> str:
    done = subprocess.run(["adb", "-s", SERIAL, *args], capture_output=True, text=True, timeout=300)
    return done.stdout + done.stderr


def shell(command: str) -> str:
    return adb("shell", command).replace("\r", "")


def server(command: str) -> str:
    found = subprocess.run(["docker", "ps", "-q", "--filter", "publish=11445"], capture_output=True, text=True)
    container = found.stdout.split()
    if not container:
        raise Stopped("there is no Samba container. Run make stores-up")
    done = subprocess.run(["docker", "exec", container[0], "sh", "-c", command], capture_output=True, text=True)
    return done.stdout


def nodes() -> list[ET.Element]:
    # A dump can hang until the screen changes again (seen once on Android 17, 2026-12-31): then it is asked anew.
    if "dumped to" not in shell("timeout 20 uiautomator dump /sdcard/walk.xml"):
        return []  # the screen was moving
    try:
        found = list(ET.fromstring(shell("cat /sdcard/walk.xml")).iter("node"))
    except ET.ParseError:
        return []
    # Of Android's own parts on a busy computer. Such a dialog about Ferry is a fault, and is left standing.
    hung = [words(n) for n in found if re.search(r"(isn.t|not) responding$", words(n))]
    if hung and "Ferry" not in hung[0]:
        print(f"        {hung[0]}: told to wait", flush=True)
        for node in found:
            if words(node) == "Wait":
                press(node)
        return []
    return found


def words(node: ET.Element) -> str:
    return node.get("text") or node.get("content-desc") or ""


def wait(what: str, find):
    end = time.time() + WAIT
    while time.time() < end:
        found = find()
        if found:
            return found
        time.sleep(0.5)
    raise Stopped(f"waited {WAIT} s for {what}")


def see(text: str, part: bool = False, last: bool = False) -> ET.Element:
    def find():
        match = [n for n in nodes() if (text in words(n) if part else words(n) == text)]
        return match[-1 if last else 0] if match else None

    # An element with no children is false, so it is wrapped.
    return wait(f"“{text}”", lambda: (lambda n: None if n is None else [n])(find()))[0]


def tap(text: str, last: bool = False) -> None:
    press(see(text, last=last))


def tap_system(text: str) -> None:
    """A button Android draws, which Android 12 writes in capitals."""
    press(wait(f"“{text}”", lambda: [n for n in nodes() if words(n).lower() == text.lower()])[0])


def press(node: ET.Element) -> None:
    left, top, right, bottom = map(int, re.findall(r"\d+", node.get("bounds", "")))
    shell(f"input tap {(left + right) // 2} {(top + bottom) // 2}")
    time.sleep(1)


def screen(shown: list[ET.Element]) -> tuple[int, int] | None:
    """How wide and high the screen is as it is held now; nothing while it cannot be read."""
    places = [list(map(int, re.findall(r"\d+", n.get("bounds", "")))) for n in shown]
    return (max(p[2] for p in places), max(p[3] for p in places)) if places else None


def column(shown: list[ET.Element], wide: int, high: int) -> int:
    """Where a finger scrolls: the middle, or that of what scrolls last, since a menu is narrow."""
    lists = [n for n in shown if n.get("scrollable") == "true"]
    if not lists:
        return wide // 2
    left, _, right, _ = map(int, re.findall(r"\d+", lists[-1].get("bounds", "")))
    # On a phone the middle too, unless it is beside a menu: a swipe there closes it.
    if wide < high and left < wide // 2 < right:
        return wide // 2
    return (left + right) // 2


def reach(text: str) -> None:
    """Scrolls down until the words are on the screen, then taps them."""
    end = time.time() + WAIT
    before, still, place, again = None, 0, None, False
    wide, high, x = 1080, 2400, 540
    while time.time() < end:
        shown = nodes()
        match = [n for n in shown if words(n) == text]
        if match:
            # A tap on a list that still moves only stops it.
            if (before is None and not again) or match[0].get("bounds") == place:
                press(match[0])
                return
            place = match[0].get("bounds")
            continue
        # At the end nothing moves any more. A few looks more, since a screen may still be opening.
        now = [(words(n), n.get("bounds")) for n in shown]
        still = still + 1 if now == before else 0
        if still > 5 and again:
            break
        if still > 5:
            # Once more from the top: the first look may have been at a screen still opening, and the row passed by.
            again, before, still = True, None, 0
            for _ in range(4):
                shell(f"input swipe {x} {high * 3 // 8} {x} {high * 7 // 10} 150")
            time.sleep(1)
            continue
        before = now
        wide, high = screen(shown) or (wide, high)
        x = column(shown, wide, high)
        shell(f"input swipe {x} {high * 7 // 10} {x} {high * 3 // 8} 400")
        time.sleep(1)
    raise Stopped(f"“{text}” is nowhere on the form")


def typed(text: str) -> None:
    """Types into the field that has the focus, and reads it back: a busy emulator doubles or loses keys."""
    came = []
    for _ in range(4):
        shell(f"input text {text}")
        time.sleep(0.5)
        field = wait("the field", lambda: [n for n in nodes() if n.get("focused") == "true" and "EditText" in n.get("class", "")])[0]
        # A field with nothing in it has its label for a text, and a password has bullets.
        if field.get("text") in (text, "\u2022" * len(text)):
            return
        came.append(field.get("text"))
        shell("input keyevent MOVE_END" + " DEL" * 40)
    raise Stopped(f"the emulator does not type “{text}” as it is, but {came}")


def fill(label: str, text: str, clear: int = 0) -> None:
    reach(label)
    if clear:
        shell("input keyevent MOVE_END" + " DEL" * clear)
    typed(text)
    if "mInputShown=true" in shell("dumpsys input_method"):
        shell("input keyevent BACK")  # the keyboard
    time.sleep(0.5)


def all_places() -> None:
    """Where something goes is asked in the folder it is in now; this is the list of every place."""
    here = lambda shown: any(words(n).endswith(" Here") for n in shown)  # "Copy Here", "Save Here"
    wait("the folder it is in", lambda: here(nodes()))
    # Beside the question a sidebar has the same word, further to the left.
    press(max(wait("the way to every place", lambda: [n for n in nodes() if words(n) == "Locations"]),
              key=lambda n: int(re.findall(r"\d+", n.get("bounds", ""))[0])))
    wait("the list of places", lambda: (lambda shown: shown and not here(shown))(nodes()))


def every_place() -> None:
    """What is shared to Ferry asks in the folder the last one went to; the first time it asks in the list."""
    wait("the question where it goes", lambda: any(words(n) in ("Save 1 file to…", "Save Here") for n in nodes()))
    if any(words(n) == "Save Here" for n in nodes()):
        all_places()


def launch() -> None:
    out = shell(f"am start -W -n {PACKAGE}/com.roadwaffle.ferry.MainActivity")
    # "timeout": the computer is busy, and Android stopped counting. What is looked for next decides.
    if "Status: ok" not in out and "Status: timeout" not in out:
        raise Stopped(f"Ferry did not open: {out.strip()}")
    took = re.search(r"WaitTime: (\d+)", out)
    print(f"        opened in {took.group(1) if took else '?'} ms{' and more' if 'timeout' in out else ''}", flush=True)


def fresh_install(welcome: bool = False) -> None:
    """Ferry as it is the first time, past Welcome unless that is what is looked at."""
    # A tap on something that is still sliding in goes nowhere.
    for scale in ("window_animation_scale", "transition_animation_scale", "animator_duration_scale"):
        shell(f"settings put global {scale} 0")
    shell("cmd statusbar collapse")  # a walk that stopped among the notifications leaves them open over everything
    adb("uninstall", PACKAGE)
    out = adb("install", APK)
    if "Success" not in out:
        raise Stopped(f"it does not install: {out.strip()}")
    launch()
    if not welcome:
        tap("Skip")

        def past():
            shown = nodes()
            # On a busy computer the first tap can come before the screen takes any.
            for node in (n for n in shown if words(n) == "Skip"):
                press(node)
            return any(words(n) == "Use this phone’s files" for n in shown)  # a narrow window and a wide one have it

        wait("Browse, after Welcome", past)


def allow_files() -> None:
    tap("Use this phone’s files")
    tap("Allow access to manage all files")
    time.sleep(1)
    shell("input keyevent BACK")
    see("This Phone")


def keep_listing() -> None:
    """Samba lists its shares through a helper that ends when it is idle, and the first list after that fails.

    Ferry asks for the list whenever it tests a connection, so the helper is kept awake while this runs.
    """

    def ask() -> None:
        while True:
            server("smbclient -L //127.0.0.1 -N >/dev/null 2>&1")
            time.sleep(3)

    server("true")  # says so when there is no server, which a thread would not
    threading.Thread(target=ask, daemon=True).start()


def add_server() -> None:
    keep_listing()
    tap("Add Location")
    see("Servers and Accounts")
    tap("Windows or NAS Share (SMB)")
    fill("Address", "10.0.2.2")
    fill("445", "11445", clear=3)
    fill("User name", "ferry")
    fill("Password", "ferry-test-secret")
    reach("One Share")
    fill("Share", "ferry")
    reach("Add")
    if int(shell("getprop ro.build.version.sdk")) >= 37:
        see("Reach servers on your network")
        tap("Allow")
        see("Allow Ferry to find", part=True)
        tap("Allow")
    see("New Folder")


def browse_server() -> None:
    tap("New Folder")
    see("Cancel")
    typed(NAME)
    tap("New Folder", last=True)
    wait("the new folder on the server", lambda: NAME in server("ls /shares/ferry").split())
    server(f"mkdir {SHARE}/Sub; echo from-the-server >{SHARE}/server.txt; echo deep >{SHARE}/Sub/deep.txt; chown -R ferry {SHARE}")
    # Folders that stopped walks left behind can fill the screen above it.
    reach(NAME)
    see("server.txt")


def first_sync() -> None:
    press(top_button("More"))  # the folder's own button, above those of its rows
    tap("Sync to Another Folder…")
    tap("A New Folder on This Phone")
    tap("Start Syncing")
    see("2 to This Phone", part=True)
    see("Up to date", part=True)
    if shell(f"cat {PHONE}/server.txt {PHONE}/Sub/deep.txt").split() != ["from-the-server", "deep"]:
        raise Stopped("the files are not on the phone as they were on the server")


def second_sync() -> None:
    shell(f"echo from-the-phone >{PHONE}/phone.txt; rm {PHONE}/Sub/deep.txt")
    tap("Sync Now")
    see("1 to trash", part=True)
    if server(f"cat {SHARE}/phone.txt").strip() != "from-the-phone":
        raise Stopped("the phone's new file is not on the server")
    if server(f"ls {SHARE}/Sub").strip():
        raise Stopped("the deleted file is still on the server")
    if server(f"cat {SHARE}/.sync-trash/*/Sub/deep.txt").strip() != "deep":
        raise Stopped("the deleted file is not in the trash")


def mirrored() -> None:
    """A folder of the server comes here one way: what changes there follows, and what is made here never goes back."""
    here = f"{PHONE}-mirror"
    server(f"mkdir -p {SHARE}-mirror/In; echo one >{SHARE}-mirror/one.txt; echo two >{SHARE}-mirror/In/two.txt; chown -R ferry {SHARE}-mirror")
    try:
        locations()
        reach("ferry")
        scrolled_to(f"{NAME}-mirror")  # other walks leave folders beside it
        button_of(f"{NAME}-mirror", "More")
        tap("Mirror to This Phone…")
        reach("A New Folder on This Phone")
        reach("Start Syncing")
        see("Up to date", part=True)
        if shell(f"cat {here}/one.txt {here}/In/two.txt").split() != ["one", "two"]:
            raise Stopped("the mirror is not what the server has")
        shell(f"echo mine >{here}/mine.txt")
        server(f"echo changed >{SHARE}-mirror/one.txt; rm {SHARE}-mirror/In/two.txt")
        sync_now()
        wait("what changed on the server", lambda: shell(f"cat {here}/one.txt").strip() == "changed")
        if server(f"ls {SHARE}-mirror").split() != ["In", "one.txt"] or server(f"cat {SHARE}-mirror/one.txt").strip() != "changed":
            raise Stopped("a mirror wrote to the folder it follows")
        if shell(f"cat {here}/mine.txt").strip() != "mine":
            raise Stopped("a mirror removed a file that it did not bring")
    finally:
        server(f"rm -rf {SHARE}-mirror")
        shell(f"rm -rf {here}")


def restart() -> None:
    """Nothing is tapped: opening Ferry syncs, with the password the Keystore kept."""
    server(f"echo again >{SHARE}/again.txt; chown ferry {SHARE}/again.txt")
    shell(f"am force-stop {PACKAGE}")
    launch()
    wait("the new file on the phone", lambda: "again" == shell(f"cat {PHONE}/again.txt 2>/dev/null").strip())
    tab("Syncs")
    see("Up to date", part=True)


def top_button(button: str) -> ET.Element:
    """The one in the bar at the top, above those of the rows."""
    return min((n for n in nodes() if words(n) == button), key=lambda n: int(re.findall(r"\d+", n.get("bounds", ""))[1]))


def sync_now() -> None:
    """The button is at the top of the sync's screen, which may have been scrolled."""
    for _ in range(4):
        shell("input swipe 540 900 540 2000 300")
    tap("Sync Now")
    # A run that began by itself just before turns the button into Stop under the finger.
    if any(words(n) == "Stopped" for n in nodes()):
        tap("Sync Now")


def tab(name: str) -> None:
    """One of the tabs, from wherever Ferry is: a screen opened from a tab hides them."""
    for _ in range(6):
        shown = [n.get("text") for n in wait("a screen", nodes)]
        if "Recents" in shown and "Settings" in shown:
            break
        shell("input keyevent BACK")
        time.sleep(1)
    tap(name)


def locations() -> None:
    """The list of locations. A tab is where it was left, which may be deep in the store of the step before."""
    tab("Browse")
    while not any(words(n) == "Add Location" for n in wait("a screen", nodes)):
        go_back()


def go_back() -> None:
    shell("input keyevent BACK")
    time.sleep(1)


def scrolled_to(name: str) -> None:
    """Scrolls the folder until the row is there: on its side, or with large letters, few rows have room."""
    for _ in range(12):
        now = wait("a screen", nodes)
        if any(words(n) == name for n in now):
            return
        wide, high = screen(now) or (1080, 2400)
        x = column(now, wide, high)
        shell(f"input swipe {x} {high * 7 // 10} {x} {high * 4 // 10} 400")
        time.sleep(1)
    raise Stopped(f"{name} is nowhere in the folder")


def button_of(row: str, button: str) -> None:
    """Presses the button that stands at the end of a row."""
    line = re.findall(r"\d+", see(row).get("bounds", ""))
    middle = (int(line[1]) + int(line[3])) / 2

    def off(node):
        at = re.findall(r"\d+", node.get("bounds", ""))
        return abs((int(at[1]) + int(at[3])) / 2 - middle)

    press(min(wait(f"“{button}”", lambda: [n for n in nodes() if words(n) == button]), key=off))


def put_back() -> None:
    """What a run removed is brought back from the sync's trash."""
    tab("Syncs")
    tap(NAME)
    reach("Trash")
    see("Sub/deep.txt")
    tap("Put Back")
    see("The trash is empty")
    if server(f"cat {SHARE}/Sub/deep.txt").strip() != "deep":
        raise Stopped("the file is not back on the server")
    go_back()


def told(kind: str) -> bool:
    """Whether a notification of Ferry's of this kind is showing."""
    return any(PACKAGE in line and kind in line for line in shell("cmd notification list").splitlines())


def settle_conflict() -> None:
    """A file emptied on the phone never replaces the one with something in it: Ferry asks."""
    shell(f": >{PHONE}/server.txt")
    sync_now()
    reach("1 conflict")
    see("server.txt")
    see("Empty (0 bytes)", part=True)
    if int(shell("getprop ro.build.version.sdk")) < 33:  # later ones allow notifications only at the first schedule
        wait("the notification of a conflict", lambda: told("conflict"))
    if server(f"cat {SHARE}/server.txt").strip() != "from-the-server":
        raise Stopped("the empty file replaced the one on the server")
    reach(f"Keep the Version in ferry › {NAME}")
    wait("the server's version on the phone", lambda: "from-the-server" in shell(f"cat {PHONE}/server.txt"))
    see("Nothing to resolve")
    wait("the conflict's notification to go", lambda: not told("conflict"))
    go_back()


def leave_out() -> None:
    """Don't Sync This on a folder, in Browse; then Sync This Again from the sync's own list."""
    tab("Browse")
    tap("This Phone")
    tap("Ferry")
    tap(NAME)
    button_of("Sub", "More")
    tap("Don’t Sync This")
    wait("the file that skips the folder", lambda: ".syncignore" in shell(f"ls -a {PHONE}/Sub"))
    shell(f"echo left-out >{PHONE}/Sub/left-out.txt; echo taken >{PHONE}/taken.txt")
    tab("Syncs")
    tap(NAME)
    sync_now()
    wait("the other file on the server", lambda: on_server("taken.txt"))
    if "left-out.txt" in server(f"ls {SHARE}/Sub"):
        raise Stopped("a folder that is not synced was synced")
    reach("Not Synced")
    see("Sub")
    tap("Sync This Again")
    see("Everything syncs")
    go_back()
    sync_now()
    wait("the folder's file on the server", lambda: "left-out.txt" in server(f"ls {SHARE}/Sub"))
    go_back()


def files_in_browse() -> None:
    """Copies two files at once to the server, answers a name that is taken, moves, searches, deletes."""
    shell(f"mkdir -p {PHONE}-own; echo one >{PHONE}-own/one.txt; echo two >{PHONE}-own/two.txt")
    server(f"mkdir -p {SHARE}/Kept; echo already >{SHARE}/Kept/two.txt; chown -R ferry {SHARE}/Kept")
    tab("Browse")
    tap("This Phone")
    tap("Ferry")
    reach(f"{NAME}-own")
    see("one.txt")

    def order():
        rows = [(int(re.findall(r"\d+", n.get("bounds"))[1]), words(n)) for n in nodes()]
        return [text for _, text in sorted(rows) if text in ("one.txt", "two.txt")]

    press(top_button("More"))
    see("Select")  # open, before a swipe that would close a menu still opening
    reach("Name")  # by name already: it turns round, behind the menu
    shell("input swipe 800 1900 800 900 400")  # the menu is longer than the screen
    see("Folders First")
    go_back()
    wait("the names the other way round", lambda: order() == ["two.txt", "one.txt"])
    press(top_button("More"))
    see("Select")  # open, before a swipe that would close a menu still opening
    reach("Name")
    go_back()
    wait("the names in order", lambda: order() == ["one.txt", "two.txt"])
    press(top_button("More"))
    tap("Select")
    tap("More")
    tap("Select All")
    tap("Copy To…")
    all_places()
    tap("ferry")
    reach(NAME)
    tap("Kept")
    tap("Copy Here")
    see("“two.txt” is already there")
    if server(f"cat {SHARE}/Kept/two.txt").strip() != "already":
        raise Stopped("a file was replaced before anybody answered")
    tap("Keep Both")
    wait("both files on the server", lambda: len(server(f"ls {SHARE}/Kept").split("\n")) == 4)
    if server(f"cat {SHARE}/Kept/one.txt {SHARE}/Kept/two.txt").split() != ["one", "already"]:
        raise Stopped("the copies on the server are not what was copied")
    button_of("one.txt", "More")
    tap("Delete")
    see("Delete “one.txt”?")
    tap("Delete", last=True)
    wait("the file to go from the phone", lambda: "one.txt" not in shell(f"ls {PHONE}-own"))
    tap("Search")
    see("Finds files", part=True)
    typed("two")
    see("two.txt")
    go_back()
    go_back()


def shared_in() -> None:
    """Another app shares a file to Ferry, which asks where it goes."""
    shell("echo shared >/sdcard/Download/walk-shared.txt")
    shell("content call --uri content://media --method scan_volume --arg external_primary")

    def known():
        row = shell("content query --uri content://media/external/file --projection _id:_display_name")
        return re.search(r"_id=(\d+), _display_name=walk-shared.txt", row)

    media = f"content://media/external/file/{wait('Android to list the file', known).group(1)}"
    shell(
        f"am start -a android.intent.action.SEND -t text/plain --eu android.intent.extra.STREAM {media} "
        f"--grant-read-uri-permission -n {PACKAGE}/com.roadwaffle.ferry.MainActivity"
    )
    every_place()
    tap("ferry")
    reach(NAME)
    tap("Kept")
    tap("Save Here")
    wait("the shared file on the server", lambda: server(f"cat {SHARE}/Kept/walk-shared.txt").strip() == "shared")
    shell(f"rm -rf /sdcard/Download/walk-shared.txt {PHONE}-own")


def vault() -> None:
    """Makes a vault on the phone, puts a folder in it, locks it and opens it again."""
    tab("Browse")
    tap("Add Location")
    reach("New Vault")
    fill("Name", f"{NAME}-vault")
    fill("Password", "walk-the-plank")
    fill("Password again", "walk-the-plank")
    reach("Create Vault")
    reach("Open Vault")
    see(f"{NAME}-vault")
    tap("New Folder")
    see("Cancel")
    typed("Hideaway")
    tap("New Folder", last=True)
    see("Hideaway")
    if "vault.cryptomator" not in shell(f"ls {PHONE}-vault") or "Hideaway" in shell(f"ls -R {PHONE}-vault"):
        raise Stopped("the vault's files are not on the phone, or show a name")
    tap("Hideaway")
    see("This folder is empty")
    time.sleep(2)
    if "not debuggable" in shell(f"run-as {PACKAGE} true"):
        print("        not looked for in Ferry's own storage: this build does not let anybody in", flush=True)
    elif found := shell(f"run-as {PACKAGE} grep -rl Hideaway . 2>/dev/null").strip():
        # SPEC §10.5: a name in a vault is not written down anywhere (found in `window.xml`, 2027-01-01).
        raise Stopped(f"a folder's name in the vault is in Ferry's own storage: {found}")
    tab("Browse")
    button_of(f"{NAME}-vault", "More")
    tap("Lock")
    see("Locked")
    tap(f"{NAME}-vault")
    tap("Unlock")
    fill("Password", "wrong-password")
    tap("Unlock")
    see("That password does not open this vault.")
    fill("Password", "walk-the-plank", clear=20)
    tap("Unlock")
    see("Hideaway")
    tab("Browse")
    button_of(f"{NAME}-vault", "More")
    tap("Remove Vault…")
    tap("Remove Vault")
    shell(f"rm -rf {PHONE}-vault")


def options() -> None:
    """A name to leave out, and a rule, are kept by the sync."""
    tab("Syncs")
    press(see(NAME, part=True))
    reach("How It Syncs")
    tap("Names Not Synced")
    # The field has the focus only once it is tapped, and a busy emulator loses keys: read back, like the others.
    press(wait("the field", lambda: [n for n in nodes() if n.get("class") == "android.widget.EditText"])[0])
    typed(".skip")
    tap("Save")
    see(".skip")
    tap("When a file changed in both folders")
    tap("Keep the newest")
    see("Keep the newest")
    go_back()
    shell(f"echo out >{PHONE}/.skip; echo in >{PHONE}/in.txt")
    sync_now()
    wait("the file that is synced", lambda: on_server("in.txt"))
    if ".skip" in server(f"ls -a {SHARE}").split():
        raise Stopped("a name that is left out was synced")
    go_back()


def put(name: str, content: bytes) -> None:
    """Puts a made file on the server."""
    found = subprocess.run(["docker", "ps", "-q", "--filter", "publish=11445"], capture_output=True, text=True)
    command = ["docker", "exec", "-i", found.stdout.split()[0], "sh", "-c", f"cat >{SHARE}/Shown/{name}"]
    subprocess.run(command, input=content, check=True)


def samples() -> None:
    server(f"mkdir -p {SHARE}/Shown")

    def chunk(kind: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    rows = b"".join(b"\0" + bytes((x * 4 % 256, y * 4 % 256, 120)[i] for x in range(64) for i in range(3)) for y in range(64))
    header = struct.pack(">IIBBBBB", 64, 64, 8, 2, 0, 0, 0)
    put("a.png", b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))
    sound = io.BytesIO()
    with wave.open(sound, "wb") as out:
        out.setnchannels(1)
        out.setsampwidth(2)
        out.setframerate(8000)
        out.writeframes(b"".join(struct.pack("<h", 3000 if i // 20 % 2 else -3000) for i in range(8000 * 20)))
    put("b.wav", sound.getvalue())
    body, places = b"%PDF-1.4\n", []
    stream = b"BT /F1 24 Tf 40 100 Td (Ferry) Tj ET"
    parts = [b"<</Type/Catalog/Pages 2 0 R>>", b"<</Type/Pages/Kids[3 0 R]/Count 1>>"]
    parts.append(b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>")
    parts.append(b"<</Length %d>>stream\n%s\nendstream" % (len(stream), stream))
    parts.append(b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>")
    for number, part in enumerate(parts, 1):
        places.append(len(body))
        body += b"%d 0 obj%s endobj\n" % (number, part)
    table = b"".join(b"%010d 00000 n \n" % at for at in places)
    end = b"xref\n0 6\n0000000000 65535 f \n" + table + b"trailer<</Size 6/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF" % len(body)
    put("c.pdf", body + end)
    put("d.txt", b"first line\r\n")
    server(f"chown -R ferry {SHARE}/Shown")


def viewers() -> None:
    """A picture, a sound, a PDF and a text, each read from the server."""
    samples()
    tab("Browse")
    tap("ferry")
    reach(NAME)  # other walks leave folders beside it
    tap("Shown")
    # Android describes no screen that keeps changing, so the sound is seen when it has played to its end:
    # then the place in it reads the same as its length.
    for name, sign, times in (("a.png", "a.png", 1), ("b.wav", "00:20", 2), ("c.pdf", "Page 1", 1)):
        tap(name)
        if name == "b.wav":
            # Nothing makes a sound unasked, and a player that stands still is not always described: its button is in the middle.
            time.sleep(4)
            wide, high = map(int, re.findall(r"(\d+)x(\d+)", shell("wm size"))[-1])
            shell(f"input tap {wide // 2} {high * 535 // 1000}")
        # A PDF has it in its menu, and its page is told by the page: the number at the foot goes after a moment.
        see("Contents" if name == "c.pdf" else "Open in Another App")
        wait(f"{name} on the screen", lambda s=sign, t=times: [n for n in nodes() if words(n) == s][t - 1 :])
        if any("cannot show" in words(n) for n in nodes()):
            raise Stopped(f"{name} is not shown")
        go_back()
    tap("d.txt")
    see("first line", part=True)  # the editor says all of its text as one
    go_back()


def acknowledgments() -> None:
    """The licences of what Ferry is built with: the list, and the text behind a row."""
    tab("Settings")
    reach("About Ferry")
    reach("Acknowledgments")
    see("The App")
    press(see("androidx.activity:activity", part=True))
    see("Source code: https://", part=True)
    see("TERMS AND CONDITIONS FOR USE", part=True)
    go_back()
    go_back()
    go_back()


def running() -> str:
    return shell(f"pidof {PACKAGE}").strip()


def leave() -> None:
    """Goes home and ends Ferry's process as Android does when it needs the memory. Not a forced stop."""
    shell("input keyevent HOME")

    def gone():
        shell(f"am kill {PACKAGE}")
        return not running()

    wait("Ferry's process to end", gone)


def on_server(name: str) -> bool:
    return name in server(f"ls {SHARE}").split()


def schedule() -> None:
    """The first schedule explains and asks, once, for the two things Android has to allow."""
    tab("Syncs")
    tap(NAME)
    reach("On a schedule")
    tap("Every 15 minutes")
    see("Sync while Ferry is closed")
    tap("Continue")
    if int(shell("getprop ro.build.version.sdk")) >= 33:
        see("send you notifications", part=True)
        tap("Allow")
    see("background", part=True)
    tap_system("Allow")
    see("Every 15 minutes")
    if PACKAGE not in shell("cmd deviceidle whitelist"):
        raise Stopped("Ferry is not exempt from battery optimisation after Allow")


def change_while_closed() -> None:
    leave()
    shell(f"echo while-closed >{PHONE}/closed.txt")
    wait("the phone's change on the server, with Ferry closed", lambda: on_server("closed.txt"))
    if server(f"cat {SHARE}/closed.txt").strip() != "while-closed":
        raise Stopped("the file on the server is not the phone's")


def ask_while_closed() -> None:
    """Most of the files vanish from the phone: the run must stop, change nothing, and say so."""
    shell(f"for i in $(seq 40); do echo $i >{PHONE}/many$i.txt; done")
    wait("forty files on the server", lambda: on_server("many40.txt") and on_server("many1.txt"))
    time.sleep(20)  # until the run that sent them has ended
    leave()
    shell(f"rm {PHONE}/many*.txt")
    wait("the notification", lambda: "needs approval" in shell("dumpsys notification --noredact"))
    if server(f"ls {SHARE} | grep -c many").strip() != "40":
        raise Stopped("a run nobody approved removed files")
    shell("cmd statusbar expand-notifications")
    tap_system("Review Changes")
    see("What it would do")
    see("Approve")
    tap("Approve")
    wait("the approved run", lambda: server(f"ls {SHARE} | grep -c many").strip() == "0")


def phone_restarts() -> None:
    # As a person restarts it. `adb reboot` skips the shutdown, and Android 12 then forgets All Files Access.
    shell("svc power reboot")
    time.sleep(20)
    adb("wait-for-device")
    wait("the phone to start", lambda: shell("getprop sys.boot_completed").strip() == "1")
    wait("the phone's storage", lambda: "closed.txt" in shell(f"ls {PHONE}"))
    # Storage can go away once more while Android starts: write until the file is there.
    file = f"{PHONE}/restarted.txt"
    wait("the file to be written", lambda: "after-restart" in shell(f"echo after-restart >{file}; sleep 3; cat {file}"))
    wait("a change after a restart, with Ferry never opened", lambda: on_server("restarted.txt"))


def asleep() -> None:
    """A schedule with the phone in deep sleep: it runs in the first maintenance window after its time."""
    leave()
    server(f"echo asleep >{SHARE}/asleep.txt; chown ferry {SHARE}/asleep.txt")
    shell("dumpsys battery unplug; input keyevent SLEEP")
    if "deep idle mode" not in shell("cmd deviceidle force-idle deep"):
        raise Stopped("the emulator does not go to sleep")
    end = time.time() + 25 * 60
    began = time.time()
    try:
        while time.time() < end:
            if shell(f"cat {PHONE}/asleep.txt 2>/dev/null").strip() == "asleep":
                state = shell("cmd deviceidle get deep").strip()
                print(f"        after {int(time.time() - began)} s, the phone {state}")
                return
            if time.time() - began > 17 * 60:
                # Android runs nothing on time in deep sleep; it lets work through in windows. A forced sleep has none.
                shell("dumpsys deviceidle step deep")
            time.sleep(10)
        raise Stopped("the schedule did not run while the phone slept")
    finally:
        shell("cmd deviceidle unforce; dumpsys battery reset; input keyevent WAKEUP; wm dismiss-keyguard")


def main() -> int:
    server("true")
    stopped = None
    steps = [fresh_install, allow_files, add_server, browse_server, first_sync, second_sync, restart]
    steps += [put_back, settle_conflict, leave_out, files_in_browse, shared_in, vault, options, viewers, acknowledgments]
    steps += [mirrored, schedule, change_while_closed, ask_while_closed, phone_restarts]
    if os.environ.get("LONG"):
        steps.append(asleep)
    walk_folder.walk = sys.modules[__name__]
    walk_git.walk = sys.modules[__name__]
    walk_connections.walk = sys.modules[__name__]
    walk_pictures.walk = sys.modules[__name__]
    steps[steps.index(restart) + 1 : steps.index(restart) + 1] = walk_folder.STEPS
    globals().update({step.__name__: step for step in walk_folder.STEPS + walk_pictures.STEPS + walk_connections.STEPS + walk_git.STEPS})
    # Before the phone restarts, after the first schedule has asked for what Android must allow.
    steps[steps.index(phone_restarts) : steps.index(phone_restarts)] = walk_pictures.STEPS + walk_connections.STEPS + walk_git.STEPS
    only = os.environ.get("ONLY")
    if only:  # the way to a first sync, then these: ONLY=schedule,change_while_closed
        way = steps[: steps.index(restart) + 1]
        steps = way + [globals()[name] for name in only.split(",")]
    if RESUME[2]:
        steps = steps[steps.index(globals()[RESUME[2]]) :]
    print(f"    in {NAME}", flush=True)
    for step in steps:
        print(f"    {step.__name__.replace('_', ' ')}", flush=True)
        try:
            step()
        except (Stopped, subprocess.TimeoutExpired, ValueError) as error:
            stopped = f"{step.__name__.replace('_', ' ')}: {error}"
            with open(FAILED, "wb") as picture:
                shot = subprocess.run(["adb", "-s", SERIAL, "exec-out", "screencap", "-p"], capture_output=True)
                picture.write(shot.stdout)
            crash = adb("logcat", "-d", "-b", "crash", "-t", "60")
            if PACKAGE in crash:
                print(crash, file=sys.stderr)
            break
    if not (stopped and os.environ.get("KEEP")):
        server(f"rm -rf {SHARE}")
        shell(f"rm -rf {PHONE} /sdcard/walk.xml")
        if any(step in walk_git.STEPS for step in steps):
            walk_git.clean()
        if any(step in walk_folder.STEPS for step in steps):
            walk_folder.clean()
        if any(step in walk_connections.STEPS for step in steps):
            walk_connections.clean()
    if stopped:
        print(f"ferry: the walk stopped at {stopped}. The screen: {FAILED}", file=sys.stderr)
        return 1
    release, sdk = shell("getprop ro.build.version.release").strip(), shell("getprop ro.build.version.sdk").strip()
    abi, page = shell("getprop ro.product.cpu.abi").strip(), shell("getconf PAGE_SIZE").strip()
    print(f"    walked: Android {release} (API {sdk}) in an emulator, {abi}, {page}-byte memory pages")
    return 0


if __name__ == "__main__":
    sys.exit(main())
