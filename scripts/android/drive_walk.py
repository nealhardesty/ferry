#!/usr/bin/env python3
"""Google Drive on a fresh install, against a stand-in for Google (SPEC §8.5).

    drive_walk.py SERIAL APK PACKAGE FAILED.png STAND_IN PICTURES

STAND_IN is the program of ferry-store's `drive_stand_in` example. It listens
on this computer only; the emulator reaches it through `adb reverse`, and a
debug build of Ferry is told of it by a file in its own folder. Nothing here
talks to Google, and nothing here shows that Google accepts Ferry.

FORM=phone (the default) or FORM=unfolded: a phone's width with its tabs, or
an unfolded phone's with the sidebar. Every step runs in the form that was
asked for. The pictures that matter most are taken in both.

It uninstalls PACKAGE first. app.sh sees to it that SERIAL is an emulator.
Standard library only.
"""

from __future__ import annotations

import base64
import os
import re
import subprocess
import sys
import time
import urllib.request

import walk
from walk import PACKAGE, Stopped, adb, go_back, press, shell, tab, wait, words

STAND_IN, PICTURES = sys.argv[5:7]
PORT = 18765
walk.WAIT = 90  # seconds: no server and no long run is waited for here
AT = f"http://127.0.0.1:{PORT}"
MADE_UP = "123456789012-made_up_for_the_walk.apps.googleusercontent.com"
TOKENS = "fake-refresh|fake-access|fake-authorization"  # what the stand-in gives out
SECRET = f"made_up_for_the_walk|{TOKENS}"  # and the client ID
# Pixels and dots per inch, as in walk_wide.py. Set in full: "reset" is the unfolded screen on a folding device.
FORMS = {"phone": ("1080x2520", 420), "unfolded": ("1968x2184", 420)}
FORM = os.environ.get("FORM") or "phone"
WIDE = FORM == "unfolded"
SIDEBAR = 735  # pixels: the 280 dp it has at that width (WindowPlan)
MIDDLE = 1400 if WIDE else 540  # a finger here is on a card and on what is beside the sidebar, never on the sidebar


def size(form: str) -> None:
    to = FORMS[form]
    shell(f"wm size {to[0]}; wm density {to[1]}")
    time.sleep(3)


# The same words can be in the sidebar and beside it. These look only at what is beside it. While a card is
# open Ferry hides all that is under it from the reader of the screen, the sidebar as well.


def box(node) -> list[int]:
    return list(map(int, re.findall(r"\d+", node.get("bounds", "0,0,0,0"))))


def found(text: str, part: bool = False) -> list:
    shown = walk.nodes()
    edge = SIDEBAR if WIDE and any(words(n) == "Hide Sidebar" for n in shown) else 0
    return [n for n in shown if (text in words(n) if part else words(n) == text) and box(n)[0] >= edge]


def see(text: str, part: bool = False, last: bool = False):
    return wait(f"“{text}”", lambda: found(text, part))[-1 if last else 0]


def tap(text: str, last: bool = False) -> None:
    press(see(text, last=last))


def swipe(start: int, end: int) -> None:
    shell(f"input swipe {MIDDLE} {start} {MIDDLE} {end} 400")
    time.sleep(1)


def scroll_to(text: str, part: bool = False):
    def there():
        match = found(text, part)
        if not match:
            swipe(1500, 900)
        return match

    return wait(f"“{text}”", there)[0]


def reach(text: str) -> None:
    press(scroll_to(text))


def top_button(button: str):
    see(button)
    return min(found(button), key=lambda n: box(n)[1])


def button_of(row: str, button: str) -> None:
    """Presses the button that stands at the end of a row."""
    line = box(see(row))
    press(min(found(button), key=lambda n: abs(sum(box(n)[1::2]) - line[1] - line[3])))


# Where a phone has tabs, a wide window has rows in the sidebar.


def side(text: str):
    """A row or a button of the sidebar: the leftmost of what has these words."""
    match = wait(f"“{text}” in the sidebar", lambda: [n for n in walk.nodes() if words(n) == text and box(n)[0] < SIDEBAR])
    return min(match, key=lambda n: box(n)[0])


def place(name: str) -> None:
    """One of the tabs, or the row or button of the sidebar that has its name."""
    home()
    if WIDE:
        press(side(name))
    else:
        tab(name)


def home() -> None:
    """Out of every card and screen, to where the locations are."""
    if not WIDE:
        return tab("Browse")
    for _ in range(6):
        if any(words(n) == "Hide Sidebar" for n in wait("a screen", walk.nodes)):
            return None
        go_back()
    raise Stopped("there is no way back to the sidebar")


def at_home(name: str) -> None:
    """Taps a location, or Add Location, where the locations are."""
    home()
    press(side(name) if WIDE else see(name))


def open_account() -> None:
    """From the menu of the location: a button on a phone, a long press in the sidebar."""
    home()
    if WIDE:
        left, top, right, bottom = box(side("Google Drive"))
        at = f"{(left + right) // 2} {(top + bottom) // 2}"
        shell(f"input swipe {at} {at} 900")
        time.sleep(1)
    else:
        button_of("Google Drive", "More")
    tap("Google account")
    scroll_to("Remove Connection…")


def open_sync() -> None:
    place("Syncs")
    tap("Photos")


def sync_now() -> None:
    """The button is at the top of the sync's screen, which may have been scrolled."""
    for _ in range(4):
        swipe(900, 2000)
    tap("Sync Now")
    # A run that began by itself just before turns the button into Stop under the finger.
    if found("Stopped"):
        tap("Sync Now")


def google(what: str) -> str:
    with urllib.request.urlopen(f"{AT}/stand-in/{what}", timeout=30) as answer:
        return answer.read().decode()


def picture(name: str) -> None:
    time.sleep(1)
    shot = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap", "-p"], capture_output=True, timeout=60)
    with open(os.path.join(PICTURES, f"{name}.png"), "wb") as file:
        file.write(shot.stdout)


def view(address: str) -> str:
    """Opens an address as another app on the phone would."""
    # To the copy that is walked: with a published Ferry beside it, Android would ask which.
    return shell(f"am start -W -a android.intent.action.VIEW -d '{address}' {PACKAGE}")


def looks(name: str) -> None:
    """The screen that is showing, on a phone and unfolded, in light and in dark."""
    try:
        for form in FORMS:
            size(form)
            for night in ("no", "yes"):
                shell(f"cmd uimode night {night}")
                time.sleep(3)
                picture(f"{name}-{form}-{'dark' if night == 'yes' else 'light'}")
    finally:
        shell("cmd uimode night no")
        size(FORM)


def browser(button: str) -> None:
    """Presses a button of the sign-in page. A browser never opened before asks its own questions first."""

    def there():
        for node in walk.nodes():
            said = words(node)
            if said == button:
                return [node]
            if said in ("Use without an account", "No thanks", "Got it", "Accept & continue", "More"):
                press(node)
                return None
        return None

    for _ in range(3):  # a slow browser loses a tap
        press(wait(f"“{button}” in the browser", there)[0])
        time.sleep(3)
        if not found(button):
            break


def install() -> None:
    size("phone")
    shell("cmd uimode night no; logcat -c")
    walk.fresh_install()  # it looks for a phone's tabs
    walk.allow_files()
    size(FORM)
    # A Chrome that was never opened shows its own welcome first, and its pages cannot always be read.
    shell("echo 'chrome --disable-fre --no-first-run --no-default-browser-check --force-renderer-accessibility' >/data/local/tmp/chrome-command-line")
    shell("am set-debug-app --persistent com.android.chrome; am force-stop com.android.chrome")
    adb("reverse", f"tcp:{PORT}", f"tcp:{PORT}")
    folder = "files/support"
    out = shell(f"run-as {PACKAGE} sh -c 'mkdir -p {folder}; printf {AT} >{folder}/drive-stand-in; cat {folder}/drive-stand-in'")
    if out.strip() != AT:
        raise Stopped(f"Ferry was not told of the stand-in: {out.strip()}")
    shell(f"am force-stop {PACKAGE}")
    walk.launch()


def wizard() -> None:
    """The steps, and the values to paste into Google's form: those of the copy that is installed."""
    at_home("Add Location")
    reach("Google Drive")
    see("Set Up Google Drive")
    press(see("Whose Drive"))  # plain text: a tap on it does nothing, and does not close the card either
    time.sleep(2)
    see("Set Up Google Drive")
    picture("1-wizard")
    reach("I have set up Drive on an iPhone or iPad")
    reach("Does Google say they are already in use?")
    see(PACKAGE)
    picture("2-client-step")
    scroll_to("somebody else", part=True)
    # An iPhone's ID is not taken; the link changes nothing but what is shown.
    view("ferry://google-client?id=com.googleusercontent.apps.123456789012-made_up_for_the_walk")
    scroll_to("That is the client ID for Ferry on an iPhone", part=True)
    picture("3-iphone-id")
    view(f"ferry://google-client?id={MADE_UP}")
    scroll_to("Ferry has your client ID")
    if any(MADE_UP in words(node) for node in walk.nodes()):
        raise Stopped("the client ID is shown whole")
    picture("4-has-id")


def refused() -> None:
    """Declined on Google's page, then closed without an answer, then a forged answer."""
    reach("Sign In to Google and Test")
    see("Stand-in for Google")
    picture("5-sign-in-page")
    browser("Refuse")
    scroll_to("Access was not given on Google’s page.")
    picture("6-declined")
    reach("Sign In to Google and Test")
    see("Stand-in for Google")
    view(f"{PACKAGE}:/oauth2redirect?code=forged\\&state=forged")
    time.sleep(2)
    see("Stand-in for Google")  # nothing happened, the page is still there
    for _ in range(3):  # Chrome may have a tip of its own open, which takes the first Back
        go_back()
        time.sleep(2)
        if not found("Stand-in for Google"):
            break
    scroll_to("Did Google show an error instead?")
    picture("7-closed")


def unticked() -> None:
    """Signed in with Drive's box left unticked: said, with nothing added."""
    to_the_button()
    browser("Allow without Drive")
    scroll_to("Ferry was not given access to Drive.")
    picture("8-unticked")


def to_the_button() -> None:
    for _ in range(4):
        swipe(900, 1900)
    reach("Sign In to Google and Test")
    see("Stand-in for Google")


def ended_behind_the_browser() -> None:
    """Android ends Ferry while the page is in front; the answer still arrives."""
    to_the_button()
    before = shell(f"pidof {PACKAGE}").strip()
    shell(f"am kill {PACKAGE}")
    time.sleep(2)
    if shell(f"pidof {PACKAGE}").strip():
        shell(f"run-as {PACKAGE} kill -9 {before}")
        time.sleep(2)
    if before in shell(f"pidof {PACKAGE}").split():
        raise Stopped("Ferry was not ended")
    see("Stand-in for Google")
    browser("Allow")
    scroll_to("Drive connected")
    if any(words(node) == "Paste the Client ID" for node in walk.nodes()):
        raise Stopped("the client ID is asked for although Drive is connected")
    scroll_to("after 7 days", part=True)  # the project of an iPhone may still be in Testing
    looks("9-connected")
    reach("Done")


def browse() -> None:
    see("Photos")
    see("Trip plan")
    looks("10-drive")
    # What Android was asked to open: with the Drive app installed and no account in it, that app
    # takes the link and closes again at once, so the screen may never be seen.
    asked = lambda: shell("logcat -d -s ActivityTaskManager | grep -c 'START.*dat=https://drive.google.com/' || true").strip()
    before = asked()
    tap("Trip plan")
    wait("the Google document to be opened at Google", lambda: asked() != before)
    time.sleep(5)
    if PACKAGE not in shell("dumpsys activity activities | grep -m1 ' ResumedActivity:'"):
        go_back()
    see("Trip plan")
    button_of("Trip plan", "More")
    see("Open in Browser")
    said = {words(node) for node in walk.nodes()}
    if not {"Rename", "Delete"} <= said or said & {"Copy To…", "Move To…", "Share"}:
        raise Stopped(f"the menu of a Google document offers {sorted(said)}")
    picture("10-document-menu")
    go_back()


FOLDERS: list[str] = []  # what Ferry made on the phone for this walk


def the_folder() -> str:
    """The folder Ferry made: "Photos 2" where somebody's "Photos" was there already."""
    row = words(see("This Phone › Ferry/", part=True))
    name = re.search(r"Ferry/(Photos( \d+)?)", row).group(1)
    FOLDERS.append(f"/sdcard/Ferry/{name}")
    return FOLDERS[0]


def sync() -> None:
    tap("Photos")
    see("one.txt")
    press(top_button("More"))
    tap("Sync to Another Folder…")
    tap("A New Folder on This Phone")
    tap("Start Syncing")
    see("2 to This Phone", part=True)
    see("Up to date", part=True)
    here = the_folder()
    if shell(f"cat '{here}/one.txt'").strip() != "from-drive":
        raise Stopped("the file is not on the phone as it is in Drive")
    shell(f"echo from-the-phone >'{here}/phone.txt'; rm '{here}/two.txt'")
    sync_now()
    wait("the phone's file in Drive", lambda: "there Photos/phone.txt from-the-phone" in google("files"))
    wait("the deleted file to leave the folder", lambda: "there Photos/two.txt" not in google("files"))
    if "deleted-for-good 0" not in google("files"):
        raise Stopped("something was deleted for good")
    picture("11-synced")


def from_settings() -> None:
    """The connection's row in Settings leads to the account, as the notification of a refused sign-in does."""
    place("Settings")
    reach("Locations and Connections")
    see("A connection is a server or an account.", part=True)
    tap("Google Drive", last=True)  # a location has the same name, and stands above it
    see("Google account")
    see("Signed in")
    home()


def trash_words() -> None:
    at_home("Google Drive")
    see("Read me.txt")
    button_of("Read me.txt", "More")
    tap("Delete")
    see("Google Drive’s trash", part=True)
    picture("12-delete")
    tap("Delete", last=True)
    wait("the file in Drive's trash", lambda: "trash" in next(l for l in google("files").splitlines() if "/Read me.txt" in l))


def signed_out_by_google() -> None:
    """Access is taken away at Google: Ferry says so, and one button mends it."""
    google("revoke")
    shell(f"am force-stop {PACKAGE}")
    walk.launch()
    at_home("Google Drive")
    press(top_button("More"))
    tap("Refresh")
    see("Google no longer accepts this sign-in.")
    see("after 7 days", part=True)
    if any("password" in words(node) for node in walk.nodes()):
        raise Stopped("it speaks of a password, and there is none")
    looks("13-expired")
    tap("Sign In Again")
    see("Google account")
    see("after 7 days", part=True)
    picture("14-sign-in-again")
    tap("Sign In Again")
    browser("Allow")
    see("Signed in")
    looks("15-account")
    go_back()
    see("Trip plan")
    # And a sync goes on by itself with the new sign-in.
    shell(f"echo after >'{FOLDERS[0]}/after.txt'")
    open_sync()
    sync_now()
    wait("the next file in Drive", lambda: "there Photos/after.txt after" in google("files"))


def remove() -> None:
    """One question names the sync that goes along, and then all of it goes, the sign-in too."""
    open_account()
    reach("Remove Connection…")
    see("uses it and will be removed too", part=True)
    see("The sign-in and the client ID", part=True)
    tap("Remove Connection and 1 Sync")
    is_gone()


def remove_in_settings() -> None:
    """Signed in once more, and removed from the list in Settings: that takes the sign-in along as well."""
    view(f"ferry://google-client?id={MADE_UP}")
    to_the_button()
    browser("Allow")
    scroll_to("Drive connected")
    reach("Done")
    see("Trip plan")
    kept_for_drive(True)
    place("Settings")
    reach("Locations and Connections")
    see("A connection is a server or an account.", part=True)
    tap("Google Drive", last=True)
    reach("Remove Connection…")
    see("The sign-in and the client ID", part=True)
    picture("16-remove-in-settings")
    tap("Remove Connection")
    is_gone()


def is_gone() -> None:
    home()
    # Something is on the screen, and none of it is the Drive or, beside the sidebar, its folder.
    ghosts = ("Google Drive", "Trip plan")
    wait("the Drive to go", lambda: (lambda all_: all_ and not any(words(n) in ghosts for n in all_))(walk.nodes()))
    kept_for_drive(False)
    nothing_secret_is_said()


def kept_for_drive(is_there: bool) -> None:
    """What the Keystore's store holds. Its files are sealed, but their names say what is in each."""

    def names() -> list[str]:
        files = shell(f"run-as {PACKAGE} ls no_backup/secrets").split()
        return [base64.urlsafe_b64decode(name + "=" * (-len(name) % 4)).decode() for name in files]

    def of_drive() -> list[str]:
        return [name for name in names() if name.startswith("account.") or name in ("drive.sign-in", "app.google-client")]

    if is_there:
        kinds = {name.rpartition(".")[2] for name in of_drive()}
        if not {"token", "client"} <= kinds:
            raise Stopped(f"the store should have the sign-in and the client ID, and has {names()}")
        return
    wait("the sign-in and the client ID to leave the store", lambda: not of_drive())


def nothing_secret_is_said() -> None:
    """Neither the client ID nor a token is in the log, the database or a notification."""
    uid = re.search(r"uid:(\d+)", shell(f"pm list packages -U {PACKAGE}")).group(1)
    own = adb("logcat", "-d", f"--uid={uid}")
    if not own.strip():
        raise Stopped("Ferry's own log could not be read")
    # Android's own window log has the address the browser shows, and in it the client ID. That is
    # Android's line and only it can read it; a token is in nobody's. Android 12 also writes the address the
    # browser comes back to, with the code in it, which works once and only with what Ferry kept to itself (PKCE).
    back = re.compile(r"ActivityTaskManager: START .*/oauth2redirect\?code=\S*fake-authorization")
    whole = "\n".join(line for line in adb("logcat", "-d").splitlines() if " adbd " not in line and not back.search(line))
    if re.search(TOKENS, whole):
        raise Stopped("a token is in the device's log")
    for what, text in (
        ("Ferry's log", own),
        ("a notification", shell("dumpsys notification --noredact")),
        ("Ferry's files", shell(f"run-as {PACKAGE} sh -c 'grep -rlaE \"{SECRET}\" .'")),
    ):
        lines = [line for line in text.splitlines() if "am start" not in line and "ferry://google-client" not in line]
        if any(re.search(SECRET, line) for line in lines) or (what == "Ferry's files" and text.strip()):
            raise Stopped(f"a secret is in {what}")


def main() -> int:
    if FORM not in FORMS:
        print(f"ferry: FORM is phone or unfolded, not {FORM}", file=sys.stderr)
        return 2
    os.makedirs(PICTURES, exist_ok=True)
    stand_in = subprocess.Popen([STAND_IN, str(PORT)], stdout=subprocess.PIPE)
    stand_in.stdout.readline()  # it says when it listens
    stopped = None
    try:
        steps = [install, wizard, refused, unticked, ended_behind_the_browser, browse, sync, from_settings, trash_words]
        steps += [signed_out_by_google, nothing_secret_is_said, remove, remove_in_settings]
        for step in steps:
            print(f"    {step.__name__.replace('_', ' ')}", flush=True)
            try:
                step()
            except (Stopped, subprocess.TimeoutExpired, OSError, ValueError) as error:
                stopped = f"{step.__name__.replace('_', ' ')}: {error}"
                shot = subprocess.run(["adb", "-s", walk.SERIAL, "exec-out", "screencap", "-p"], capture_output=True)
                with open(walk.FAILED, "wb") as file:
                    file.write(shot.stdout)
                break
    finally:
        shell("wm size reset; wm density reset; cmd uimode night no; am clear-debug-app; rm -f /data/local/tmp/chrome-command-line")
        for folder in FOLDERS:
            shell(f"rm -r '{folder}'")
        stand_in.terminate()
        adb("reverse", "--remove", f"tcp:{PORT}")
    if stopped:
        print(f"ferry: the walk stopped at {stopped}. The screen: {walk.FAILED}", file=sys.stderr)
        return 1
    print(f"    walked ({FORM}) against a stand-in, not Google. Pictures: {PICTURES}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
