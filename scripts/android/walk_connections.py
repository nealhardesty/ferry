"""The connections part of walk.py: changing one, signing in again, WebDAV and S3 (SPEC §8.10, §16.2).

A wrong password typed in the form, and the right one after it; the password
changed on the server while Ferry is closed, and the notification that leads
to the form; then a WebDAV server and an S3 bucket added, browsed and synced
both ways. The servers are those of `make stores-up` (their made-up accounts
are in scripts/stores/compose.yml). The Samba account's password is changed for
one step and put back, so nothing else may use that server meanwhile.
"""

import subprocess
import time

walk = None  # walk.py itself, which has the screen and the phone
SECRET = "ferry-test-secret"
WRONG = "not-the-password"
CHANGED = "changed-on-the-server"
CONNECTION = "ferry"  # named after its share
DAV = "http://127.0.0.1:18080"
S3 = "http://127.0.0.1:19000/ferry-test"


def its_page():
    """The page of a connection. Its locations stand below the edge; this button does not, and waits for a test."""
    walk.see("Test Connection")


def open_connection(name):
    """Its page, from Settings."""
    walk.tab("Settings")
    walk.reach("Locations and Connections")
    walk.see("A connection is a server or an account.", part=True)
    # A location can have the same name, and stands above it.
    walk.tap(name, last=True)
    its_page()


def sign_in(password):
    """From the page of a connection whose sign-in was refused, until the form is saved."""
    walk.tap("Sign In…")
    walk.see("Domain (optional)")
    walk.fill("Password", password)
    walk.reach("Save")
    its_page()


def connected():
    walk.see("Connected, ", part=True)
    if any("Needs sign-in" in walk.words(n) or walk.words(n) == "Sign In…" for n in walk.nodes()):
        raise walk.Stopped("the page says connected, and still asks to sign in")


def set_server_password(password):
    walk.server(f"printf '{password}\\n{password}\\n' | smbpasswd -s ferry")
    # The server itself is asked, so that a step never passes because the change did not take.
    # By opening the share: its list of shares fails now and then (SPEC §27, 2026-12-29).
    if "blocks of size" not in walk.server(f"smbclient //127.0.0.1/ferry -U 'ferry%{password}' -c ls 2>&1"):
        raise walk.Stopped("the password was not changed on the server")


def change_connection() -> None:
    """The form of a connection in use: its shares are fixed, and an empty password keeps the one there is."""
    open_connection(CONNECTION)
    walk.reach("Edit…")
    walk.see("Domain (optional)")
    walk.reach("Syncs use this connection. To use other shares, add another connection.")
    walk.reach("Save")
    its_page()
    if any("Needs sign-in" in walk.words(n) for n in walk.nodes()):
        raise walk.Stopped("saving the form as it was lost the password")
    walk.reach("Edit…")
    walk.see("Domain (optional)")
    walk.fill("Password", WRONG)
    walk.reach("Save")
    # It is tested without being asked.
    walk.see("Needs sign-in", part=True)
    walk.see("The sign-in was not accepted.", part=True)


def sign_in_again() -> None:
    """From the folder that no longer opens, and back to it."""
    walk.tab("Browse")
    walk.tap(CONNECTION)
    walk.see("The sign-in was not accepted.", part=True)
    walk.tap("Sign In…")
    its_page()
    sign_in(SECRET)
    connected()
    walk.go_back()
    walk.see(walk.NAME[:4], part=True)  # its own folder may be below the edge
    walk.wait(
        "the refusal to go from the folder",
        lambda: not any("not accepted" in walk.words(n) for n in walk.nodes()),
    )
    walk.shell(f"echo signed-in >{walk.PHONE}/signed-in.txt")
    walk.tab("Syncs")
    walk.tap(walk.NAME)
    walk.sync_now()
    walk.wait("the phone's file on the server", lambda: walk.on_server("signed-in.txt"))


def told_to_sign_in() -> None:
    """The password changes on the server, with Ferry closed. Needs `schedule`, which asks for notifications."""
    # Its process ends first: a session that is signed in stays so.
    walk.leave()
    set_server_password(CHANGED)
    try:
        walk.shell(f"echo refused >{walk.PHONE}/refused.txt")
        walk.wait(
            "the notification",
            lambda: "needs you to sign in again" in walk.shell("dumpsys notification --noredact"),
        )
        if walk.on_server("refused.txt"):
            raise walk.Stopped("the file reached a server that refused the sign-in")
        walk.shell("cmd statusbar expand-notifications")
        walk.press(walk.see("needs you to sign in again", part=True))
        its_page()
        walk.see("Needs sign-in", part=True)
        sign_in(CHANGED)
        connected()
        walk.tab("Syncs")
        walk.tap(walk.NAME)
        walk.sync_now()
        walk.wait("the file that waited, on the server", lambda: walk.on_server("refused.txt"))
    finally:
        set_server_password(SECRET)
    # For the steps after this one.
    open_connection(CONNECTION)
    walk.reach("Edit…")
    walk.see("Domain (optional)")
    walk.fill("Password", SECRET)
    walk.reach("Save")
    connected()


def http(method, url, body=None):
    """The other side, over the server's own protocol: its answer is what any other program would get."""
    sign = ["--aws-sigv4", "aws:amz:us-east-1:s3"] if url.startswith(S3) else []
    data = ["--data-binary", body] if body is not None else []
    done = subprocess.run(
        ["curl", "-s", "-f", "-m", "30", "-X", method, "-u", f"ferry:{SECRET}", *sign, *data, url],
        capture_output=True,
        text=True,
    )
    return done.stdout if done.returncode == 0 else None


def put(url, text):
    if http("PUT", url, text) is None:
        raise walk.Stopped(f"the server did not take {url}. Run make stores-up")


def try_store(kind, location, base, fields):
    """Adds it, makes a folder on it, and syncs that folder with the phone, both ways."""
    folder = f"{walk.NAME}-{kind}"
    walk.locations()
    walk.reach("Add Location")
    walk.see("Servers and Accounts")
    walk.reach({"dav": "WebDAV or Nextcloud", "s3": "S3 Bucket"}[kind])
    for label, text in fields:
        walk.fill(label, text)
    walk.reach("Add")
    if kind == "dav":
        walk.tap("Go On Anyway")  # its password goes over plain HTTP
    walk.tap("New Folder")
    walk.see("Cancel")
    walk.typed(folder)
    walk.tap("New Folder", last=True)
    if kind == "s3":
        # It keeps no empty folders, so the new one is opened to be filled.
        walk.see("On this kind of storage a folder exists once something is in it.")
        put(f"{base}/{folder}/server.txt", "from-the-server")
        walk.press(walk.top_button("More"))
        walk.tap("Refresh")
    else:
        walk.see(folder)
        put(f"{base}/{folder}/server.txt", "from-the-server")
        walk.tap(folder)
    walk.see("server.txt")
    walk.press(walk.top_button("More"))
    walk.tap("Sync to Another Folder…")
    walk.tap("A New Folder on This Phone")
    walk.tap("Start Syncing")
    phone = f"/sdcard/Ferry/{folder}"
    walk.wait("the server's file on the phone", lambda: "from-the-server" == walk.shell(f"cat {phone}/server.txt").strip())
    walk.see("Up to date", part=True)
    walk.shell(f"echo from-the-phone >{phone}/phone.txt; rm {phone}/server.txt")
    walk.sync_now()
    walk.wait(
        "the phone's file on the server",
        lambda: (http("GET", f"{base}/{folder}/phone.txt") or "").strip() == "from-the-phone",
    )
    walk.wait("the deleted file to leave the server", lambda: http("GET", f"{base}/{folder}/server.txt") is None)
    walk.see("1 to trash", part=True)
    open_connection(location)
    connected()


def web_dav() -> None:
    try_store(
        "dav",
        "10.0.2.2",
        DAV,
        [("Address", "http://10.0.2.2:18080"), ("User name", "ferry"), ("Password", SECRET)],
    )


def s3() -> None:
    try_store(
        "s3",
        "ferry-test",
        S3,
        [
            ("Bucket", "ferry-test"),
            ("Endpoint (empty for Amazon)", "http://10.0.2.2:19000"),
            ("Access key ID", "ferry"),
            ("Secret access key", SECRET),
        ],
    )


def s3_prefix() -> None:
    """Part of a bucket: what does not start with the prefix is not there."""
    put(f"{S3}/{walk.NAME}-s3/part/inside.txt", "inside")
    put(f"{S3}/{walk.NAME}-s3/outside.txt", "outside")
    walk.locations()
    walk.reach("Add Location")
    walk.see("Servers and Accounts")
    walk.reach("S3 Bucket")
    for label, text in (
        ("Bucket", "ferry-test"),
        ("Prefix", f"{walk.NAME}-s3/part"),
        ("Endpoint (empty for Amazon)", "http://10.0.2.2:19000"),
        ("Access key ID", "ferry"),
        ("Secret access key", SECRET),
        ("Name", "Part"),
    ):
        walk.fill(label, text)
    walk.reach("Add")
    walk.see("inside.txt")
    if any(walk.words(n) in ("outside.txt", "part") for n in walk.nodes()):
        raise walk.Stopped("the prefix does not hold")


def smb_shares() -> None:
    """One Share, and its name is not known: the server is asked, and the person chooses."""
    walk.locations()
    walk.reach("Add Location")
    walk.see("Servers and Accounts")
    walk.reach("Windows or NAS Share (SMB)")
    walk.fill("Address", "10.0.2.2")
    walk.fill("445", "11445", clear=3)
    walk.fill("User name", "ferry")
    walk.fill("Password", SECRET)
    walk.reach("One Share")
    walk.reach("Add")
    walk.reach("ferry-ro")
    walk.reach("Add")
    walk.reach(walk.NAME)
    walk.see("server.txt")


def clean():
    """What the steps left on the phone and the two servers."""
    walk.shell(f"rm -rf /sdcard/Ferry/{walk.NAME}-dav /sdcard/Ferry/{walk.NAME}-s3")
    for port, folder in ((18080, f"/data/{walk.NAME}-dav"), (19000, f"/data/ferry-test/{walk.NAME}-s3")):
        found = subprocess.run(["docker", "ps", "-q", "--filter", f"publish={port}"], capture_output=True, text=True)
        for container in found.stdout.split():
            subprocess.run(["docker", "exec", container, "rm", "-rf", folder], capture_output=True)


def mobile_data():
    """A large copy on mobile data asks first (SPEC §9.7): Cancel, Continue, and Wi-Fi that comes back unasked."""
    walk.shell(f"mkdir -p {walk.PHONE}-big; dd if=/dev/zero of={walk.PHONE}-big/big.bin bs=1048576 count=110")
    walk.server(f"mkdir -p {walk.SHARE}/Big; chown -R ferry {walk.SHARE}/Big")

    def there():
        return walk.server(f"stat -c %s {walk.SHARE}/Big/big.bin 2>/dev/null").strip()

    def copy():
        walk.button_of("big.bin", "More")
        walk.tap("Copy To…")
        walk.all_places()
        for name in ("ferry", walk.NAME, "Big"):
            walk.reach(name)
        walk.tap("Copy Here")

    def asked():
        walk.see("You are on mobile data. This is ", part=True)
        time.sleep(2)
        if there():
            raise walk.Stopped("the file was sent before anybody answered")

    walk.tab("Browse")
    walk.reach("This Phone")
    walk.reach("Ferry")
    walk.reach(f"{walk.NAME}-big")
    walk.shell("svc wifi disable")
    try:
        time.sleep(5)
        copy()
        asked()
        walk.tap("Cancel")
        time.sleep(3)
        if there():
            raise walk.Stopped("the file was sent all the same")
        copy()
        asked()
        walk.tap("Continue")
        walk.wait("the file on the server", lambda: there() == str(110 * 1048576))
        walk.server(f"rm {walk.SHARE}/Big/big.bin")
        copy()
        asked()
    finally:
        walk.shell("svc wifi enable")
    walk.wait("the file, once Wi-Fi is back", lambda: there() == str(110 * 1048576))
    if any("mobile data" in walk.words(n) for n in walk.nodes()):
        raise walk.Stopped("it still asks on Wi-Fi")
    walk.shell(f"rm -rf {walk.PHONE}-big")


STEPS = [mobile_data, change_connection, sign_in_again, told_to_sign_in, web_dav, s3, s3_prefix, smb_shares]
