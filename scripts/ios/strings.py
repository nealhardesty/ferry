#!/usr/bin/env python3
"""The string catalogue (SPEC §22.9): every piece of text the app shows.

    strings.py check   The catalogue parses, is in English, and holds no
                       string marked stale. Runs anywhere.
    strings.py sync    Brings the catalogue in step with the source: adds the
                       strings the last build found, marks the ones it no
                       longer found. Needs `make ios-build` first, because
                       only the compiler knows which literals are text
                       (a `LocalizedStringResource` property looks like any
                       other string to a parser). Mac only.
    strings.py verify  Fails if `sync` would change anything. Mac only.

Standard library only.
"""

import glob
import json
import os
import shutil
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
# One catalogue for each target that shows text: the app, and the share
# and widget extensions, each a program of its own with a bundle of its own.
CATALOGS = [
    ("Ferry", os.path.join(ROOT, "apple", "Ferry", "Resources", "Localizable.xcstrings")),
    ("FerryShare", os.path.join(ROOT, "apple", "FerryShare", "Localizable.xcstrings")),
    ("FerryWidgets", os.path.join(ROOT, "apple", "FerryWidgets", "Localizable.xcstrings")),
]
DERIVED = os.path.join(os.environ.get("IOS_BUILD_DIR") or os.path.join(ROOT, "apple", "build"), "DerivedData")


def fail(message):
    print("ferry: " + message, file=sys.stderr)
    sys.exit(1)


def load(path):
    try:
        with open(path, encoding="utf-8") as handle:
            return json.load(handle)
    except (OSError, ValueError) as error:
        fail("the string catalogue does not parse: %s" % error)


def check():
    for target, path in CATALOGS:
        catalog = load(path)
        if catalog.get("sourceLanguage") != "en":
            fail("%s: the string catalogue's source language must be en (SPEC §22.9)" % target)
        strings = catalog.get("strings", {})
        stale = sorted(key for key, value in strings.items() if value.get("extractionState") == "stale")
        if stale:
            fail("%s: the string catalogue holds %d string(s) no longer in the source: %s. Run make ios-strings."
                 % (target, len(stale), ", ".join(repr(key) for key in stale[:5])))
        print("%s: the string catalogue holds %d strings." % (target, len(strings)))


def stringsdata(target):
    pattern = os.path.join(DERIVED, "Build", "Intermediates.noindex", "Ferry.build", "*",
                           target + ".build", "Objects-normal", "*", "*.stringsdata")
    found = sorted(glob.glob(pattern))
    if not found:
        fail("no build has extracted the strings of %s yet. Run make ios-build first." % target)
    # One configuration and architecture is enough; take the newest build.
    newest = max(found, key=os.path.getmtime)
    folder = os.path.dirname(newest)
    return [path for path in found if os.path.dirname(path) == folder]


def synced_copy(target, catalog):
    """Runs Xcode's own tool on a copy of the catalogue and returns its path."""
    copy = os.path.join(tempfile.mkdtemp(prefix="ferry-strings-"), "Localizable.xcstrings")
    shutil.copyfile(catalog, copy)
    command = ["xcrun", "xcstringstool", "sync", copy]
    for path in stringsdata(target):
        command += ["--stringsdata", path]
    done = subprocess.run(command, capture_output=True, text=True, check=False)
    if done.returncode != 0:
        fail("xcstringstool failed: " + (done.stderr or done.stdout).strip())
    return copy


def sync(write):
    stepped = [sync_one(target, catalog, write) for target, catalog in CATALOGS]
    if not write and not all(stepped):
        fail("the string catalogue is out of step with the source. Run make ios-strings.")


def sync_one(target, catalog, write):
    """Returns whether the catalogue was already in step."""
    copy = synced_copy(target, catalog)
    before, after = load(catalog), load(copy)
    # English text is its own key, so a string the source no longer has is
    # simply removed; there is no translation to lose yet.
    after["strings"] = {key: value for key, value in after.get("strings", {}).items()
                        if value.get("extractionState") != "stale"}
    added = sorted(set(after["strings"]) - set(before.get("strings", {})))
    removed = sorted(set(before.get("strings", {})) - set(after["strings"]))
    shutil.rmtree(os.path.dirname(copy), ignore_errors=True)
    if not added and not removed and before.get("strings") == after["strings"]:
        print("%s: the string catalogue is in step with the source (%d strings)." % (target, len(after["strings"])))
        return True
    for key in added:
        print("  + %s: %r" % (target, key))
    for key in removed:
        print("  - %s: %r" % (target, key))
    if not write:
        return False
    with open(catalog, "w", encoding="utf-8") as handle:
        json.dump(after, handle, indent=2, ensure_ascii=False, sort_keys=True, separators=(",", " : "))
        handle.write("\n")
    print("%s: updated the string catalogue: %d added, %d removed." % (target, len(added), len(removed)))
    return False


def main():
    mode = sys.argv[1] if len(sys.argv) > 1 else "check"
    if mode == "check":
        check()
    elif mode == "sync":
        sync(write=True)
    elif mode == "verify":
        sync(write=False)
    else:
        fail("usage: strings.py check|sync|verify")


if __name__ == "__main__":
    main()
