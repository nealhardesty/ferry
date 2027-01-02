#!/usr/bin/env python3
"""The app itself on Android (SPEC §16.1, §16.2, §21.2, §22.7): a right click with a mouse, the keys, About and
Diagnostics, the strip of running syncs, and what another app may ask for: a vault, a folder, a file to keep.

    walk_app_more.py SERIAL APK PACKAGE FAILED.png PICTURES

A fresh install in an emulator. The mouse is one that Android's own `uinput` makes, since `input mouse` has no right
button. Nothing here needs a server.
"""

from __future__ import annotations

import atexit
import http.server
import json
import os
import re
import subprocess
import sys
import threading
import time

import walk
from walk import Stopped, button_of, fill, go_back, launch, nodes, press, reach, see, shell, tab, tap, wait, words

PICTURES = sys.argv[5]
HOME = "/sdcard/Ferry"
KEY: list[str] = []


def picture(name: str) -> None:
    shot = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap", "-p"], capture_output=True)
    with open(os.path.join(PICTURES, f"{name}.png"), "wb") as file:
        file.write(shot.stdout)


def shown(text: str) -> bool:
    return any(words(n) == text for n in nodes())


def middle(node) -> tuple[int, int]:
    left, top, right, bottom = map(int, re.findall(r"\d+", node.get("bounds", "")))
    return (left + right) // 2, (top + bottom) // 2


class Mouse:
    """EV_KEY with the left and the right button, EV_REL with x and y."""

    RIGHT = 273

    def __init__(self) -> None:
        self.pipe = subprocess.Popen(
            ["adb", "-s", walk.SERIAL, "shell", "uinput", "-"], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, text=True
        )
        atexit.register(self.close)
        self.send(
            command="register",
            name="Walk Mouse",
            vid=0x18D1,
            pid=0x0001,
            bus="usb",
            configuration=[{"type": 100, "data": [1, 2]}, {"type": 101, "data": [272, 273]}, {"type": 102, "data": [0, 1]}],
        )
        time.sleep(3)

    def send(self, **what) -> None:
        self.pipe.stdin.write(json.dumps({"id": 1, **what}) + "\n")
        self.pipe.stdin.flush()

    def move(self, x: int, y: int) -> None:
        self.send(command="inject", events=[2, 0, x, 2, 1, y, 0, 0, 0])
        time.sleep(0.03)

    def at(self) -> tuple[int, int]:
        found = re.findall(r"source=MOUSE.*xCursorPosition=([\d.]+), yCursorPosition=([\d.]+)", shell("dumpsys input"))
        if not found:
            raise Stopped("Android does not say where the mouse is")
        return int(float(found[-1][0])), int(float(found[-1][1]))

    def to(self, x: int, y: int) -> None:
        """Android makes a fast mouse faster, so it goes there in steps and looks."""
        self.move(1, 1)
        time.sleep(0.2)
        for _ in range(40):
            now = self.at()
            off = (x - now[0], y - now[1])
            if max(map(abs, off)) <= 6:
                return
            self.move(*(max(-200, min(200, int(d * 0.5) or d)) for d in off))
            time.sleep(0.1)
        raise Stopped(f"the mouse did not get to {x}, {y}")

    def right_click(self, node) -> None:
        self.to(*middle(node))
        for down in (1, 0):
            self.send(command="inject", events=[1, self.RIGHT, down, 0, 0, 0])
            time.sleep(0.15)
        time.sleep(1)

    def close(self) -> None:
        if self.pipe.poll() is None:
            self.pipe.stdin.close()
            self.pipe.wait(10)


walk.WAIT = 60  # seconds: no server and no long run is waited for here


def begin() -> None:
    shell(f"rm -rf {HOME}; cmd uimode night no; settings put system font_scale 1.0")
    walk.fresh_install()
    shell(f"mkdir -p {HOME}/Room/Inner/Deep {HOME}/Kept; echo one >{HOME}/Room/one.txt; echo two >{HOME}/Room/two.txt")
    walk.allow_files()


def room() -> None:
    launch()
    walk.locations()
    for name in ("This Phone", "Ferry", "Room"):
        reach(name)
    see("one.txt")


def view(name: str) -> None:
    press(walk.top_button("More"))
    tap(name)
    go_back()  # the menu stays, for a second choice
    see("two.txt")


def right_click() -> None:
    """The menu of a file, an icon and a tree row, and neither opened nor ticked."""
    room()
    mouse = Mouse()
    for name in ("List", "Icons", "Tree"):
        if name != "List":
            view(name)
        mouse.right_click(see("one.txt"))
        see("Get Info")
        picture(f"01-right-click-{name.lower()}")
        go_back()
        see("two.txt")
    view("List")
    mouse.close()


def keys() -> None:
    """Ctrl Shift for Refresh and Transfers, Ctrl Alt for the tabs by number."""
    room()
    shell(f"echo three >{HOME}/Room/three.txt")
    shell("input keycombination 113 59 46")  # Ctrl Shift R
    see("three.txt")
    shell("input keycombination 113 59 48")  # Ctrl Shift T
    see("No Transfers")
    go_back()
    for number, name in ((9, "Syncs"), (10, "Recents")):
        shell(f"input keycombination 113 57 {number}")
        wait(f"the tab {name}", lambda: [n for n in nodes() if n.get("selected") == "true" and name in everything(n)])
    shell("input keycombination 113 57 8")
    see("three.txt")  # Browse is as it was left


def everything(node) -> str:
    return " ".join(words(n) for n in node.iter("node"))


def about() -> None:
    tab("Settings")
    reach("About Ferry")
    see("Version")
    see("has not been audited", part=True)
    picture("02-about")
    harder("02-about")
    shell(f"am force-stop {walk.PACKAGE}")  # on its side Settings is a page over a folder, and stays one
    launch()
    tab("Settings")
    reach("Diagnostics")
    reach("Last start")
    picture("03-last-start")
    go_back()
    reach("Notifications")
    reach("Learn More in Help")
    go_back()
    go_back()
    reach("Appearance")
    tap("Default view")
    tap("Tree")
    wait("Tree as what a folder starts with", lambda: shown("Tree"))
    tap("Tree")
    tap("List")


def harder(name: str) -> None:
    """The same screen in the dark with the largest text, and then on its side."""
    try:
        shell("cmd uimode night yes; settings put system font_scale 2.0")
        time.sleep(3)
        picture(f"{name}-dark-large")
        shell("settings put system font_scale 1.0; settings put system accelerometer_rotation 0; settings put system user_rotation 1")
        time.sleep(3)
        picture(f"{name}-side")
    finally:
        shell("cmd uimode night no; settings put system font_scale 1.0; settings put system user_rotation 0")
        time.sleep(2)


def done() -> list[int]:
    """How many files each running sync has done, in the order of the list."""
    return [int(m.group(1)) for n in nodes() if (m := re.fullmatch(r"(\d+) of \d+", words(n)))]


def strip() -> None:
    """Two syncs at once, seen from deep in a folder: one line, a list, and Stop for one of them."""
    shell(f"rm -rf /sdcard/Left /sdcard/Right; mkdir -p {HOME}/Left; cd {HOME}/Left; i=0; "
          "while [ $i -lt 6000 ]; do echo $i >$i.txt; i=$((i+1)); done; cp -r ../Left ../Right")
    tab("Settings")
    reach("One-Tap Sync")
    tap("This Phone")
    go_back()
    walk.locations()
    for name in ("This Phone", "Ferry"):
        reach(name)
    for name in ("Left", "Right"):
        button_of(name, "More")
        tap("Sync to This Phone")
        see(f"Syncing {name} to This Phone › {name}")
    reach("Room")
    reach("Inner")
    reach("Deep")
    wait("the strip, with both", lambda: any("Syncing 2 folders" in words(n) for n in nodes()))
    picture("04-strip")
    harder("04-strip")
    press(next(n for n in nodes() if "Syncing 2 folders" in words(n)))
    see("Syncing Now")
    picture("05-running")
    before = done()
    press(see("Stop Left"))
    # What it had copied is itself a change of a folder that is synced on change, so the core soon begins a new run
    # (SPEC §5.7): then it counts from the start. Turn Off is what holds.
    wait("the run to end", lambda: len(now := done()) < 2 or now[0] < before[0])
    off = see("Turn off “Left”")
    picture("05-stopped")
    press(off)
    wait("the offer to go", lambda: not shown("Turn off “Left”"))
    wait("the run to end for good", lambda: not shown("Stop Left"))
    copied = len(shell("ls /sdcard/Left").split())
    time.sleep(40)
    if shown("Stop Left") or len(shell("ls /sdcard/Left").split()) != copied:
        raise Stopped("a sync that was turned off runs again")
    go_back()


def turned() -> None:
    """A page opened from Settings, turned on its side and back, still leads to Settings."""
    for turns in ((1, 0), (1,)):
        shell(f"am force-stop {walk.PACKAGE}")
        launch()
        tab("Settings")
        reach("Appearance")
        see("Default view")
        try:
            for turn in turns:
                shell(f"settings put system accelerometer_rotation 0; settings put system user_rotation {turn}")
                time.sleep(4)
            see("Default view")
            go_back()
            time.sleep(2)
            if shown("Default view"):
                raise Stopped("Back did not close the page")
            see("Locations and Connections")
            picture(f"09-turned-{len(turns)}")
        finally:
            shell("settings put system user_rotation 0")
            time.sleep(3)


def outside() -> None:
    """Any app can start Ferry's screen, with whatever it likes: it goes nowhere but by a link."""
    main = f"{walk.PACKAGE}/com.roadwaffle.ferry.MainActivity"
    # It opens in the folder it was left in, and there it stays.
    shell(f"am force-stop {walk.PACKAGE}")
    launch()
    time.sleep(3)
    usual = [words(n) for n in nodes() if words(n)]
    if "This Phone" not in usual:
        raise Stopped(f"it does not open where it was left: {usual}")
    for word in ("transfers", "vault-asked", "repository", "review"):
        shell(f"am force-stop {walk.PACKAGE}")
        shell(f"am start -W -n {main} -a {word}.1 --es go {word} --el id 1")
        time.sleep(3)
        if [words(n) for n in nodes() if words(n)] != usual:
            raise Stopped(f"another app led to {word}")
    told = shell(f"am start -W -n {walk.PACKAGE}/com.roadwaffle.ferry.FromFerry -a transfers.0 --es go transfers")
    time.sleep(3)
    if shown("Transfers"):
        raise Stopped(f"another app can start the inner door: {told}")
    shell(f"am start -W -a android.intent.action.VIEW -d ferry://syncs -p {walk.PACKAGE}")
    wait("a link to lead to Syncs", lambda: [n for n in nodes() if n.get("selected") == "true" and "Syncs" in everything(n)])


class Heard(http.server.BaseHTTPRequestHandler):
    """A server that is not there for anybody, and remembers whether a password came."""

    came: list[bool] = []

    def refuse(self) -> None:
        Heard.came.append("Authorization" in self.headers)
        self.send_response(503)
        self.send_header("Content-Length", "0")
        self.end_headers()

    do_GET = do_HEAD = do_OPTIONS = do_PROPFIND = refuse

    def log_message(self, *_) -> None:
        pass


def plain_http() -> None:
    """A password goes over http:// only once the person said so, and nothing is asked of the server before."""
    shell(f"pm grant {walk.PACKAGE} android.permission.ACCESS_LOCAL_NETWORK")
    server = http.server.ThreadingHTTPServer(("0.0.0.0", 0), Heard)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    walk.locations()
    reach("Add Location")
    see("Servers and Accounts")
    reach("WebDAV or Nextcloud")
    for label, text in (("Address", f"http://10.0.2.2:{server.server_port}"), ("User name", "ferry"), ("Password", "walk-the-plank")):
        fill(label, text)
    reach("Add")
    see("This password would travel unencrypted")
    picture("08-plain-http")
    tap("Cancel")
    time.sleep(2)
    if Heard.came:
        raise Stopped("the server was asked before the person agreed")
    reach("Add")
    tap("Go On Anyway")
    wait("the server to be asked", lambda: Heard.came)
    server.shutdown()


def ask(action: str, *extras: str) -> None:
    shell(f"am broadcast -p {walk.PACKAGE} -a com.roadwaffle.ferry.action.{action} {' '.join(extras)}")


def automation_page() -> None:
    launch()
    tab("Settings")
    reach("Automation")


def copied_key() -> str:
    """Only Ferry can read the key, so it is copied there and put into its own search field."""
    tap("Key")
    see("Copied")
    room()
    press(walk.top_button("Search"))
    press(wait("the field", lambda: [n for n in nodes() if n.get("class") == "android.widget.EditText"])[0])
    shell("input keyevent 279")
    found = wait("the key", lambda: [m for n in nodes() if (m := re.fullmatch(r"[0-9a-f]{32}", n.get("text", "")))])
    shell("input keyevent BACK")
    return f"--es key {found[0].group(0)}"


def number_of(name: str) -> str:
    """Under its name on the page; the last, since a sync further up can be called the same. A tap would copy it."""
    for _ in range(8):
        said = [words(n) for n in nodes()]
        if name in said:
            at = len(said) - 1 - said[::-1].index(name)
            number = next((m for w in said[at + 1 : at + 3] if (m := re.search(r"\d+", w))), None)
            if number:
                return number.group(0)
        shell("input swipe 540 1700 540 1100 400")
        time.sleep(1)
    raise Stopped(f"“{name}” has no number on the page")


def notices() -> str:
    return shell("dumpsys notification --noredact")


def automation() -> None:
    """A file to a favorite, a folder and a vault to go to, and nothing opened by itself."""
    shell(f"pm grant {walk.PACKAGE} android.permission.POST_NOTIFICATIONS")
    launch()
    walk.locations()
    for name in ("This Phone", "Ferry"):
        reach(name)
    button_of("Kept", "More")
    tap("Add to Favorites")
    walk.locations()
    tap("Add Location")
    reach("New Vault")
    fill("Name", "Safe")
    fill("Password", "walk-the-plank")
    fill("Password again", "walk-the-plank")
    reach("Create Vault")
    see("Safe is ready")
    tap("Done")
    automation_page()
    tap("Let Other Apps Use Ferry")
    KEY.append(copied_key())
    automation_page()
    vault, favorite = number_of("Safe"), number_of("Kept")
    picture("06-numbers")
    harder("06-numbers")
    shell("input keyevent HOME")
    shell("echo new >/sdcard/Download/list.txt")
    save = (f"--el favorite {favorite}", "--es path /sdcard/Download/list.txt")
    ask("SAVE", *save)
    time.sleep(3)
    if shell(f"ls {HOME}/Kept").strip():
        raise Stopped("a request without the key saved a file")
    ask("SAVE", *save, KEY[0])
    wait("the file in the favorite", lambda: shell(f"cat {HOME}/Kept/list.txt 2>/dev/null").strip() == "new")
    shell("echo newer >/sdcard/Download/list.txt")
    ask("SAVE", *save, KEY[0])
    wait("the question, as a notification", lambda: "Ferry has a question" in notices())
    if shell(f"cat {HOME}/Kept/list.txt").strip() != "new" or shell("cat /sdcard/Download/list.txt").strip() != "newer":
        raise Stopped("a name that was taken was replaced")
    ask("LOCK_VAULT", f"--el vault {vault}", KEY[0])
    time.sleep(3)
    ask("UNLOCK_VAULT", f"--el vault {vault}", KEY[0])
    wait("the vault, as a notification", lambda: "Unlock “Safe”?" in notices())
    door = f"am start -W -n {walk.PACKAGE}/com.roadwaffle.ferry.runtime.AutomationDoor -a com.roadwaffle.ferry.action."
    shell(f"{door}UNLOCK_VAULT --el vault {vault}")
    time.sleep(3)
    if shown("Password"):
        raise Stopped("a request without the key brought up the vault")
    shell(f"{door}UNLOCK_VAULT --el vault {vault} {KEY[0]}")
    see("“list.txt” is already there")
    tap("Skip")
    see("Password")
    picture("07-vault-asked")
    go_back()
    shell(f"{door}OPEN_FOLDER --el favorite {favorite} {KEY[0]}")
    see("list.txt")
    if shell(f"cat {HOME}/Kept/list.txt").strip() != "new":
        raise Stopped("the file that was there is not the same")


def notice(words_of: str) -> None:
    """From the notification, as a person goes there."""
    wait(f"the notification “{words_of}”", lambda: words_of in notices())
    shell("cmd statusbar expand-notifications")
    press(see(words_of, part=True))


def sync_number(name: str) -> str:
    automation_page()
    return number_of(name)


def told() -> None:
    """Runs that nobody watched, each with what it needs: a changed sync and a first run."""
    shell(f"mkdir -p {HOME}/Plan; echo a >{HOME}/Plan/a.txt")
    new_sync("Plan", "A New Folder on This Phone", review=False)
    see("Up to date", part=True)
    number = sync_number("Plan")
    tab("Syncs")
    tap("Plan")
    reach("How It Syncs")
    tap("Two-way")
    tap("Mirror")
    tap("Change")
    see("The other folder is made a copy of the first.")
    time.sleep(2)
    shell("input keyevent HOME")
    time.sleep(2)
    ask("SYNC", f"--el sync {number}", KEY[0])
    notice("“Plan” needs approval")
    see("Approve")
    picture("10-told-changed")
    walk.go_back()  # it stays stopped
    shell(f"mkdir -p {HOME}/First; echo a >{HOME}/First/a.txt")
    new_sync("First", "A New Folder on This Phone", review=True)
    tap("Review Changes")
    see("Approve")
    walk.go_back()
    number = sync_number("First")
    shell("input keyevent HOME")
    time.sleep(2)
    ask("SYNC", f"--el sync {number}", KEY[0])
    notice("“First” needs approval")
    see("Approve")
    picture("11-told-first")
    walk.go_back()


def told_vault() -> None:
    """A run that waits for a locked vault: its notification leads to the vault's own question."""
    shell(f"mkdir -p {HOME}/Hidden; echo b >{HOME}/Hidden/b.txt")
    new_sync("Hidden", "Safe", review=False)  # automation() has locked it, so its password is asked for
    see("Up to date", part=True)
    number = sync_number("Hidden and Safe")
    automation_page()
    ask("LOCK_VAULT", f"--el vault {number_of('Safe')}", KEY[0])
    shell(f"echo c >{HOME}/Hidden/c.txt")
    shell("input keyevent HOME")
    time.sleep(2)
    ask("SYNC", f"--el sync {number}", KEY[0])
    wait("the notification for the vault", lambda: "“Hidden and Safe” is waiting for a vault" in notices())
    shell("cmd statusbar expand-notifications")
    see("“Hidden and Safe” is waiting for a vault")
    picture("12-told-vault")
    tap("Unlock")
    see("Password")
    picture("13-told-unlock")


def new_sync(name: str, to: str, review: bool) -> None:
    launch()
    walk.locations()
    for folder in ("This Phone", "Ferry"):
        reach(folder)
    button_of(name, "More")
    # The second once One-Tap Sync has a place to go to.
    ways = ("Sync This Folder…", "Sync to Another Folder…")
    press(wait("the way to a new sync", lambda: [n for n in nodes() if words(n) in ways])[0])
    tap(to)
    if to == "Safe":
        fill("Password", "walk-the-plank")
        tap("Unlock")
        see("With this")
        tap(to)  # open now, and chosen
    if review:
        reach("Review the First Run")
    reach("Start Syncing")


STEPS = [right_click, keys, about, turned, outside, plain_http, strip, automation, told, told_vault]


def main() -> int:
    os.makedirs(PICTURES, exist_ok=True)
    wanted = os.environ.get("ONLY", "").split()
    started = time.time()
    failed = []
    print("  begin", flush=True)
    begin()
    for step in STEPS:
        if wanted and step.__name__ not in wanted:
            continue
        print(f"  {step.__name__}", flush=True)
        try:
            shell(f"am force-stop {walk.PACKAGE}")
            launch()
            step()
        except Stopped as why:  # each step starts Ferry anew, so it can still be tried
            shot = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap", "-p"], capture_output=True)
            at = f"{PICTURES}/failed-{step.__name__}.png"
            for path in (at, sys.argv[4]):
                with open(path, "wb") as file:
                    file.write(shot.stdout)
            print(f"  Failed: {why}. The screen is in {at}", flush=True)
            failed.append(step.__name__)
    if failed:
        print(f"Stopped: {', '.join(failed)} did not pass", flush=True)
        return 1
    print(f"Done in {time.time() - started:.0f} s. Pictures: {PICTURES}", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
