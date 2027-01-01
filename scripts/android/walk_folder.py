"""What stands round the files of a folder (SPEC §16.2, §16.4), as steps of walk.py: the path and its copy, what is
under the list, an empty folder with its Add Files, and a server that is away."""

import re
import time

walk = None  # set by walk.py, whose helpers these are

OLD = "Showing what was here last time."


def tree() -> str:
    return f"{walk.PHONE}-tree"


def crumb(name: str) -> list:
    """A part of the path: its line is between the bar and the files, and a folder below can have the same name."""
    top = lambda node: int(re.findall(r"\d+", node.get("bounds", ""))[1])
    found = sorted((n for n in walk.nodes() if walk.words(n) == name and n.get("class") == "android.widget.TextView"), key=top)
    bar = top(walk.top_button("More"))
    return [n for n in found if bar + 100 < top(n) < bar + 200]


def hold(node) -> None:
    left, top, right, bottom = map(int, re.findall(r"\d+", node.get("bounds", "")))
    x, y = (left + right) // 2, (top + bottom) // 2
    walk.shell(f"input swipe {x} {y} {x} {y} 900")
    time.sleep(1)


def path_bar() -> None:
    """Down three folders, up two with one tap, and the whole path copied by a long press."""
    walk.shell(f"mkdir -p {tree()}/Upper/Lower/Empty; cd {tree()}/Upper/Lower; echo a >a.txt; echo b >b.txt; echo c >.c.txt")
    walk.tab("Browse")
    walk.locations()
    for name in ("This Phone", "Ferry", f"{walk.NAME}-tree", "Upper", "Lower"):
        walk.reach(name)
    walk.see("a.txt")
    hold(walk.wait("the path", lambda: crumb("Upper"))[0])
    walk.press(walk.top_button("Search"))
    walk.see("Finds files", part=True)
    walk.shell("input keyevent KEYCODE_PASTE")
    walk.see(f"Ferry/{walk.NAME}-tree/Upper/Lower", part=True)
    walk.go_back()
    if not any(walk.words(n) == "a.txt" for n in walk.wait("a screen", walk.nodes)):
        walk.go_back()
    walk.press(walk.wait("the path", lambda: crumb(f"{walk.NAME}-tree"))[0])
    walk.see("Upper")
    if crumb("Upper"):
        raise walk.Stopped("a tap on a folder of the path did not go there")


def under_the_list() -> None:
    """How many there are, how many are hidden, and the room left."""
    walk.reach("Upper")
    walk.reach("Lower")
    walk.see("a.txt")
    walk.press(walk.top_button("More"))
    shown = any(walk.words(n) == "Hide Hidden Files" for n in walk.nodes())
    if shown:
        walk.tap("Hide Hidden Files")
    else:
        walk.go_back()
    walk.see("3 items · 1 hidden · ", part=True)
    walk.see(" available", part=True)
    walk.press(walk.top_button("More"))
    walk.tap("Show Hidden Files")
    walk.see("4 items · ", part=True)


def empty_folder() -> None:
    """Says so, and its one button brings files in from wherever the system can find them."""
    walk.shell(f"echo picked >/sdcard/Download/{walk.NAME}-picked.txt")
    walk.reach("Empty")
    walk.see("This folder is empty")
    walk.tap("Add Files")
    walk.wait("the system's picker", lambda: "documentsui" in walk.shell("dumpsys activity activities | grep topResumed"))
    if not any(walk.words(n) == f"{walk.NAME}-picked.txt" for n in walk.wait("a screen", walk.nodes)):
        walk.tap("Show roots")
        walk.tap("Downloads")
    walk.tap(f"{walk.NAME}-picked.txt")
    if any(walk.words(n) in ("Open", "Select", "SELECT", "OPEN") for n in walk.nodes()):
        walk.press(next(n for n in walk.nodes() if walk.words(n) in ("Open", "Select", "SELECT", "OPEN")))
    file = f"{tree()}/Upper/Lower/Empty/{walk.NAME}-picked.txt"
    walk.wait("the chosen file in the folder", lambda: walk.shell(f"cat {file} 2>/dev/null").strip() == "picked")
    walk.see(f"{walk.NAME}-picked.txt")
    walk.see("1 item · ", part=True)


def server_away() -> None:
    """What was there last time stays, and says that it is old; Try Again once the server is back."""
    walk.locations()
    walk.reach("ferry")
    walk.reach(walk.NAME)
    walk.see("server.txt")
    walk.shell("cmd connectivity airplane-mode enable")
    try:
        walk.press(walk.top_button("More"))
        walk.tap("Refresh")
        walk.see(OLD)
        walk.see("The server is not answering.")
        walk.see("server.txt")
    finally:
        walk.shell("cmd connectivity airplane-mode disable")
    walk.wait("the network", lambda: "1 received" in walk.shell("ping -c 1 -W 1 10.0.2.2"))

    def fresh():
        shown = walk.nodes()
        again = [n for n in shown if walk.words(n) == "Try Again"]
        if again:
            walk.press(again[0])
        return shown and not again and any(walk.words(n) == "server.txt" for n in shown)

    walk.wait("the folder as it is now", fresh)


def clean() -> None:
    walk.shell(f"rm -rf {tree()} /sdcard/Download/{walk.NAME}-picked.txt")


STEPS = [path_bar, under_the_list, empty_folder, server_away]
