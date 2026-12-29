#!/usr/bin/env python3
"""The first minutes with Ferry, on a fresh install, as a person has them.

    walk.py SERIAL APK PACKAGE FAILED.png

Allow files, add a server, sync a folder both ways, delete a file, close
Ferry, open it again. The app is driven from outside, through the screen, so
any APK can be walked: the very file that is going to be released too, which
is shrunk and has no test code in it. What reached the server is read on the
server, the Samba container of `make stores-up` (its made-up account is in
scripts/stores/compose.yml); an emulator reaches it at 10.0.2.2.

It uninstalls PACKAGE first. app.sh sees to it that SERIAL is an emulator.
Standard library only.
"""

from __future__ import annotations

import re
import subprocess
import sys
import time
import xml.etree.ElementTree as ET

SERIAL, APK, PACKAGE, FAILED = sys.argv[1:5]
WAIT = 90  # seconds: a busy computer is slow, not broken
NAME = f"walk{int(time.time())}"
PHONE = f"/sdcard/Ferry/{NAME}"
SHARE = f"/shares/ferry/{NAME}"


class Stopped(Exception):
    """A step did not get where it should."""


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
    if "dumped to" not in shell("uiautomator dump /sdcard/walk.xml"):
        return []  # the screen was moving
    try:
        return list(ET.fromstring(shell("cat /sdcard/walk.xml")).iter("node"))
    except ET.ParseError:
        return []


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


def press(node: ET.Element) -> None:
    left, top, right, bottom = map(int, re.findall(r"\d+", node.get("bounds", "")))
    shell(f"input tap {(left + right) // 2} {(top + bottom) // 2}")
    time.sleep(1)


def reach(text: str) -> None:
    """Scrolls down until the words are on the screen, then taps them."""
    for _ in range(6):
        match = [n for n in nodes() if words(n) == text]
        if match:
            press(match[0])
            return
        shell("input swipe 540 1700 540 900 400")
        time.sleep(1)
    raise Stopped(f"“{text}” is nowhere on the form")


def fill(label: str, text: str, clear: int = 0) -> None:
    reach(label)
    if clear:
        shell("input keyevent MOVE_END" + " DEL" * clear)
    shell(f"input text {text}")
    if "mInputShown=true" in shell("dumpsys input_method"):
        shell("input keyevent BACK")  # the keyboard
    time.sleep(0.5)


def launch() -> None:
    out = shell(f"am start -W -n {PACKAGE}/com.roadwaffle.ferry.MainActivity")
    if "Status: ok" not in out:
        raise Stopped(f"Ferry did not open: {out.strip()}")


def fresh_install() -> None:
    adb("uninstall", PACKAGE)
    out = adb("install", APK)
    if "Success" not in out:
        raise Stopped(f"it does not install: {out.strip()}")
    launch()
    see("Browse")


def allow_files() -> None:
    tap("Use this phone’s files")
    tap("Allow access to manage all files")
    time.sleep(1)
    shell("input keyevent BACK")
    see("This Phone")


def add_server() -> None:
    tap("Add Location")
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
    shell(f"input text {NAME}")
    tap("New Folder", last=True)
    see(NAME)
    if NAME not in server("ls /shares/ferry").split():
        raise Stopped("the new folder is not on the server")
    server(f"mkdir {SHARE}/Sub; echo from-the-server >{SHARE}/server.txt; echo deep >{SHARE}/Sub/deep.txt; chown -R ferry {SHARE}")
    tap(NAME)
    see("server.txt")


def first_sync() -> None:
    top = min((n for n in nodes() if words(n) == "More"), key=lambda n: int(re.findall(r"\d+", n.get("bounds", ""))[1]))
    press(top)  # the folder's own button, above those of its rows
    tap("Sync This Folder…")
    tap("A New Folder on This Phone")
    tap("Start Syncing")
    see("2 to This Phone", part=True)
    see("Up to date")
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


def restart() -> None:
    """Nothing is tapped: opening Ferry syncs, with the password the Keystore kept."""
    server(f"echo again >{SHARE}/again.txt; chown ferry {SHARE}/again.txt")
    shell(f"am force-stop {PACKAGE}")
    launch()
    wait("the new file on the phone", lambda: "again" == shell(f"cat {PHONE}/again.txt 2>/dev/null").strip())
    tap("Syncs")
    see("Up to date", part=True)


def main() -> int:
    server("true")
    stopped = None
    for step in (fresh_install, allow_files, add_server, browse_server, first_sync, second_sync, restart):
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
    server(f"rm -rf {SHARE}")
    shell(f"rm -rf {PHONE} /sdcard/walk.xml")
    if stopped:
        print(f"ferry: the walk stopped at {stopped}. The screen: {FAILED}", file=sys.stderr)
        return 1
    release, sdk = shell("getprop ro.build.version.release").strip(), shell("getprop ro.build.version.sdk").strip()
    abi, page = shell("getprop ro.product.cpu.abi").strip(), shell("getconf PAGE_SIZE").strip()
    print(f"    walked: Android {release} (API {sdk}) in an emulator, {abi}, {page}-byte memory pages")
    return 0


if __name__ == "__main__":
    sys.exit(main())
