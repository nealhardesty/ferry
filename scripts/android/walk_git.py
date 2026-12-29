"""The git part of walk.py: a repository as a person has it on a phone (SPEC §11).

Clone from a server with its own certificate, commit, sync, a branch, a
conflict and its way out, discard and put back, a sync with Ferry closed, a
notification, and removal. The server is the Gitea of `make git-stores-up`
(its made-up account is in scripts/git/up.sh); an emulator reaches it at
10.0.2.2. What reached it is read there. The working copy is on the phone's
shared storage, where other apps change it: here `adb shell`, which is another
user than Ferry, as another app is.
"""

import base64
import json
import os
import ssl
import subprocess
import tempfile
import time
import urllib.error
import urllib.request

walk = None  # walk.py itself, which has the screen and the phone
HOST = "https://127.0.0.1:19443"
PHONE_HOST = "https://10.0.2.2:19443"
USER, PASSWORD = "ferry", "ferry-test-secret"
AUTH = "Authorization: Basic " + base64.b64encode(f"{USER}:{PASSWORD}".encode()).decode()


def api(method, path, body=None):
    trust = ssl.create_default_context()
    trust.check_hostname, trust.verify_mode = False, ssl.CERT_NONE  # this computer's own test server
    data = json.dumps(body).encode() if body else None
    request = urllib.request.Request(f"{HOST}/api/v1{path}", method=method, data=data)
    name, value = AUTH.split(": ", 1)
    request.add_header(name, value)
    request.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(request, context=trust, timeout=60) as answer:
            text = answer.read()
            return json.loads(text) if text else {}
    except urllib.error.HTTPError as error:
        if error.code == 404:
            return None
        raise walk.Stopped(f"the git server answered {error.code} to {method} {path}")
    except urllib.error.URLError as error:
        raise walk.Stopped(f"there is no git server ({error.reason}). Run make git-stores-up")


def name():
    return f"{walk.NAME}-git"


def folder():
    return f"/sdcard/Ferry/Repositories/{name()}"


class Computer:
    """The other side: somebody with a computer and plain git."""

    def __init__(self):
        self.held = tempfile.TemporaryDirectory(prefix="ferry-walk-git.")
        self.path = os.path.join(self.held.name, "work")
        self.run("clone", "-q", f"{HOST}/{USER}/{name()}.git", self.path, at=self.held.name)

    def run(self, *words, at=None):
        # The sign-in goes through the environment, where no list of processes shows it.
        settings = {"http.extraHeader": AUTH, "http.sslVerify": "false", "user.name": "Computer"}
        settings.update({"user.email": "computer@example.invalid", "init.defaultBranch": "main"})
        env = dict(os.environ, GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_SYSTEM="/dev/null")
        env["GIT_CONFIG_COUNT"] = str(len(settings))
        for number, (key, value) in enumerate(settings.items()):
            env[f"GIT_CONFIG_KEY_{number}"], env[f"GIT_CONFIG_VALUE_{number}"] = key, value
        done = subprocess.run(["git", *words], cwd=at or self.path, env=env, capture_output=True, text=True)
        if done.returncode:
            raise walk.Stopped(f"git {words[0]} on the computer: {done.stderr.strip()}")
        return done.stdout

    def write(self, file, text):
        path = os.path.join(self.path, file)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8", newline="") as out:
            out.write(text)

    def push(self, message):
        self.run("add", "-A")
        self.run("commit", "-q", "-m", message)
        self.run("push", "-q", "origin", "HEAD")

    def shown(self, branch, file):
        self.run("fetch", "-q", "origin")
        return self.run("show", f"origin/{branch}:{file}")


computer = None


def other():
    global computer
    computer = computer or Computer()
    return computer


def on_phone(file):
    return walk.shell(f"cat '{folder()}/{file}' 2>/dev/null")


def open_repository():
    walk.tab("Browse")
    walk.reach(name())
    walk.see("Sync")
    walk.press(walk.see("main"))  # the bar under the path: the branch, and how it stands
    walk.see("History")


def git_clone():
    """From a server that vouches for itself: its certificate is shown, and nothing goes to it before Trust."""
    api("POST", "/user/repos", {"name": name(), "private": True, "auto_init": False, "default_branch": "main"})
    start = other()
    start.run("checkout", "-q", "-B", "main")
    start.write("read me.txt", "first line\nsecond line\nthird line\n")
    start.write("Folder/deep/Ünïcode.txt", "deep\n")
    start.write("windows.txt", "one\r\ntwo\r\n")
    start.write("run.sh", "#!/bin/sh\necho hello\n")
    os.chmod(os.path.join(start.path, "run.sh"), 0o755)
    os.symlink("read me.txt", os.path.join(start.path, "link"))
    start.push("First")
    walk.tab("Browse")
    walk.reach("Add Location")
    walk.reach("Git Repository")
    walk.fill("Address", f"{PHONE_HOST}/{USER}/{name()}.git")
    walk.fill("User name", USER)
    walk.fill("Token", PASSWORD)
    walk.reach("Clone")
    asks = ("Allow", "Trust This Certificate")
    shown = walk.wait("a question", lambda: [n for n in walk.nodes() if walk.words(n) in asks])
    if walk.words(shown[0]) == "Allow":
        walk.tap("Allow")
        walk.see("Allow Ferry to find", part=True)
        walk.tap("Allow")
    walk.tap("Trust This Certificate")
    walk.see("Sync")
    walk.see("No changes")
    if on_phone("read me.txt") != "first line\nsecond line\nthird line\n" or on_phone("Folder/deep/Ünïcode.txt") != "deep\n":
        raise walk.Stopped("the files on the phone are not those of the repository")
    # The phone's storage has neither links nor the executable bit: neither may look like a change.
    print(f"        there: {walk.shell(f'ls -l {folder()}').strip()}", flush=True)
    walk.shell(f"am force-stop {walk.PACKAGE}")
    walk.launch()
    walk.tab("Browse")
    walk.reach(name())
    walk.see("No changes")


def git_commit():
    """Another app changes a file; the first commit asks for a name, once, and goes on."""
    walk.shell(f"echo 'from another app' >{folder()}/new.txt")
    walk.shell(f"printf 'first line\\nsecond line\\nthird, from the phone\\n' >'{folder()}/read me.txt'")
    open_repository()
    walk.see("2 changes")
    walk.tap("Changes")
    walk.see("new.txt")
    walk.tap("read me.txt")
    walk.see("third, from the phone", part=True)
    walk.go_back()
    walk.fill("Message", "Phone")
    walk.reach("Commit All")
    walk.see("Your name for commits")
    walk.fill("Name", "Kim")
    walk.fill("Email", "kim@example.invalid")
    walk.tap("Continue")
    walk.see("No changes")
    walk.go_back()
    walk.see("1 to push")


def git_sync():
    """The button brings the other side's commit, and puts the phone's on top of it."""
    other().write("Folder/computer.txt", "from the computer\n")
    other().push("Computer")
    walk.tap("Sync")
    walk.wait("the computer's file on the phone", lambda: on_phone("Folder/computer.txt") == "from the computer\n")
    walk.see("No changes")
    if other().shown("main", "new.txt") != "from another app\n":
        raise walk.Stopped("the phone's commit is not on the server")
    said = other().run("log", "origin/main", "-2", "--format=%s by %an <%ae>").split("\n")[:2]
    if said != ["Phone by Kim <kim@example.invalid>", "Computer by Computer <computer@example.invalid>"]:
        raise walk.Stopped(f"the history on the server is {said}")
    # What the phone cannot keep must be on the server as it was: the executable bit, and the link.
    kinds = other().run("ls-tree", "origin/main", "run.sh", "link")
    if "100755 blob" not in kinds or "120000 blob" not in kinds:
        raise walk.Stopped(f"the server's files changed in kind: {kinds}")


def git_discard():
    walk.shell(f"echo 'thrown away' >{folder()}/new.txt")
    walk.tap("Changes")
    walk.tap("new.txt")
    walk.tap("Discard…")
    walk.see("Discard the changes to “new.txt”?")
    walk.tap("Discard Changes")
    walk.wait("the file as committed", lambda: on_phone("new.txt") == "from another app\n")
    walk.reach("Put Back")
    walk.wait("the discarded file back", lambda: on_phone("new.txt") == "thrown away\n")
    walk.shell(f"echo 'from another app' >{folder()}/new.txt")
    walk.go_back()


def git_branch():
    walk.reach("Branches")
    walk.tap("New Branch")
    walk.see("It starts from “main”", part=True)
    walk.fill("Branch name", "phone-work")
    walk.tap("Create")
    walk.see("phone-work")
    walk.go_back()
    walk.shell(f"echo 'on the branch' >{folder()}/branch.txt")
    walk.tap("Sync")  # it commits, and publishes the branch
    walk.wait("the branch on the server", lambda: api("GET", f"/repos/{USER}/{name()}/branches/phone-work"))
    walk.see("No changes")
    walk.reach("Branches")
    walk.tap("main")
    walk.wait("main's files", lambda: not on_phone("branch.txt"))
    walk.go_back()


def git_conflict():
    """Both sides change one line. Nothing is pushed over anything; the work goes to a new branch."""
    other().run("pull", "-q", "--ff-only", "origin", "main")
    other().write("read me.txt", "the computer's line\nsecond line\nthird, from the phone\n")
    other().push("Computer again")
    walk.shell(f"printf 'the phone has another\\nsecond line\\nthird, from the phone\\n' >'{folder()}/read me.txt'")
    walk.tap("Sync")
    walk.see("Both Have Changed")
    walk.see("You and the remote changed the same files.")
    walk.see("read me.txt")
    if not on_phone("read me.txt").startswith("the phone has another"):
        raise walk.Stopped("the phone's version is gone")
    walk.reach("Push to a New Branch")
    walk.see("History")
    names = [branch["name"] for branch in api("GET", f"/repos/{USER}/{name()}/branches")]
    made = [one for one in names if one not in ("main", "phone-work")]
    if len(made) != 1 or not other().shown(made[0], "read me.txt").startswith("the phone has another"):
        raise walk.Stopped(f"the phone's work is not on a branch of its own: {names}")
    if not other().shown("main", "read me.txt").startswith("the computer's line"):
        raise walk.Stopped("the computer's commit was replaced")
    walk.reach("Branches")
    walk.tap("main")
    walk.go_back()
    walk.tap("Sync")
    walk.wait("the computer's line", lambda: on_phone("read me.txt").startswith("the computer's line"))
    walk.see("No changes")


def git_while_closed():
    """A repository that syncs by itself, with Ferry's process gone."""
    walk.reach("Repository Settings")
    walk.tap("Sync automatically")
    time.sleep(2)
    if any(walk.words(n) == "Sync while Ferry is closed" for n in walk.wait("a screen", walk.nodes)):
        walk.tap("Continue")
        if int(walk.shell("getprop ro.build.version.sdk")) >= 33:
            walk.see("send you notifications", part=True)
            walk.tap("Allow")
        walk.see("background", part=True)
        walk.tap_system("Allow")
    walk.see("After changes")
    time.sleep(5)
    walk.leave()
    walk.shell(f"echo 'with Ferry closed' >{folder()}/closed.txt")
    listed = f"/repos/{USER}/{name()}/contents/closed.txt?ref=main"
    walk.wait("the phone's file on the server, with Ferry closed", lambda: api("GET", listed))


def git_told():
    """A conflict nobody watched: nothing is pushed, and a notification that names no file opens the repository."""
    time.sleep(10)
    other().run("pull", "-q", "--ff-only", "origin", "main")
    other().write("closed.txt", "the computer's\n")
    other().push("Computer once more")
    walk.leave()
    walk.shell(f"echo 'the other one' >{folder()}/closed.txt")
    walk.wait("the notification", lambda: walk.told("repo"))
    shown = walk.shell("dumpsys notification --noredact")
    ours = [block for block in shown.split("NotificationRecord(") if f"pkg={walk.PACKAGE}" in block]
    if any("closed.txt" in block for block in ours):
        raise walk.Stopped("a notification names a file")
    if other().shown("main", "closed.txt") != "the computer's\n":
        raise walk.Stopped("a sync nobody watched replaced the other side's work")
    walk.shell("cmd statusbar expand-notifications")
    walk.press(walk.see(name(), part=True))
    walk.see("See What to Do")


def git_removed():
    walk.reach("Repository Settings")
    walk.reach("Remove from Ferry…")
    walk.see("No file is touched", part=True)
    walk.tap("Remove")
    walk.tab("Browse")
    if ".git" not in walk.shell(f"ls -a {folder()}") or on_phone("closed.txt") != "the other one\n":
        raise walk.Stopped("removing a repository from Ferry touched its files")


STEPS = [git_clone, git_commit, git_sync, git_discard, git_branch, git_conflict, git_while_closed, git_told, git_removed]


def clean():
    if api("GET", f"/repos/{USER}/{name()}"):
        api("DELETE", f"/repos/{USER}/{name()}")
    walk.shell(f"rm -rf {folder()}")
