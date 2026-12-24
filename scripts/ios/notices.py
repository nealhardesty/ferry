#!/usr/bin/env python3
"""make ios-notices: the licence notices of the Rust crates the app links.

    notices.py write  ABOUT_JSON OUT    turns cargo-about's JSON into the file
                                        the app shows (SPEC §19.8)
    notices.py accepted ABOUT_TOML DENY_TOML
                                        fails unless the two files allow the
                                        same licences
    notices.py check  OUT               what make ios-release-check asks of
                                        the file in a built app

The file written is JSON, one object:

    {"format": 1,
     "crates": [{"name": "tokio", "version": "1.2.3", "licence": "MIT",
                 "source": "https://github.com/tokio-rs/tokio", "texts": [4]}],
     "texts":  [{"licence": "MIT", "name": "MIT License", "text": "..."}]}

`texts` holds each distinct licence text once, and a crate names the ones
that are its own by their place in that list. `source` is where the crate's
source code is: MPL-2.0 asks that whoever receives the binary be told, and
it is shown for every crate. The standard library only: the build has no
Python packages.
"""

import json
import re
import sys

FORMAT = 1
# Linked into every build of the core, whatever its features: if it is not
# in the list, the list was made from the wrong graph.
ALWAYS = "tokio"
# Never allowed in the core (deny.toml). A notice for one means the licence
# check was bypassed.
REFUSED = re.compile(r"\b(A?GPL|LGPL|SSPL)\b")


def die(text):
    sys.stderr.write("error: " + text + "\n")
    sys.exit(1)


def source_of(crate):
    """Where a crate's source is: its repository, or its page on crates.io."""
    for key in ("repository", "homepage"):
        value = (crate.get(key) or "").strip()
        if value.startswith("https://") or value.startswith("http://"):
            return value
    return "https://crates.io/crates/%s/%s" % (crate["name"], crate["version"])


def write(about_path, out_path):
    with open(about_path, encoding="utf-8") as handle:
        about = json.load(handle)
    texts = []
    crates = {}
    for licence in about["licenses"]:
        text = licence["text"].replace("\r\n", "\n").strip("\n")
        if not text:
            die("cargo-about gave an empty text for " + licence["id"])
        if REFUSED.search(licence["id"]):
            die("a %s notice is in the list: deny.toml refuses that licence" % licence["id"])
        index = len(texts)
        texts.append({"licence": licence["id"], "name": licence["name"], "text": text})
        for use in licence["used_by"]:
            crate = use["crate"]
            key = (crate["name"], crate["version"])
            entry = crates.setdefault(
                key,
                {
                    "name": crate["name"],
                    "version": crate["version"],
                    "licence": crate.get("license") or licence["id"],
                    "source": source_of(crate),
                    "texts": [],
                    "kinds": [],
                },
            )
            entry["texts"].append(index)
            entry["kinds"].append(licence["id"])
    # Every crate of the graph has a text, or the build stops: a crate with
    # no notice is the thing this file exists to prevent.
    for crate in about["crates"]:
        package = crate["package"]
        if (package["name"], package["version"]) not in crates:
            die("no licence text was found for %s %s" % (package["name"], package["version"]))
    listed = []
    for key in sorted(crates, key=lambda k: (k[0].lower(), k[1])):
        entry = crates[key]
        # The licence a person is shown is the one whose text ships: the
        # choice made, not the offer (`MIT`, not `MIT OR Apache-2.0`).
        entry["licence"] = " AND ".join(sorted(set(entry.pop("kinds"))))
        listed.append(entry)
    if not any(entry["name"] == ALWAYS for entry in listed):
        die("%s is not among the crates: the notices were made from the wrong graph" % ALWAYS)
    for entry in listed:
        if "MPL" in entry["licence"] and not entry["source"]:
            die("%s is under %s and has no source address" % (entry["name"], entry["licence"]))
    with open(out_path, "w", encoding="utf-8") as handle:
        json.dump({"format": FORMAT, "crates": listed, "texts": texts}, handle, ensure_ascii=False, sort_keys=True)
        handle.write("\n")
    kinds = sorted({text["licence"] for text in texts})
    print("%d crates, %d licence texts (%s)" % (len(listed), len(texts), ", ".join(kinds)))


def strings_of(path, key):
    """The strings of `key = [ ... ]` at the top of a TOML file, and of
    every `allow = [ ... ]` inside an inline exception table. Enough TOML
    for these two files; no TOML reader is in Python 3.9's library."""
    with open(path, encoding="utf-8") as handle:
        text = re.sub(r"(?m)#.*$", "", handle.read())
    found = set()
    for match in re.finditer(r"(?ms)^\s*%s\s*=\s*\[(.*?)\]" % re.escape(key), text):
        found.update(re.findall(r'"([^"]+)"', match.group(1)))
    return found


def accepted(about_toml, deny_toml):
    with open(deny_toml, encoding="utf-8") as handle:
        deny_text = re.sub(r"(?m)#.*$", "", handle.read())
    licences = re.search(r"(?ms)^\[licenses\]\s*$(.*?)(?=^\[)", deny_text)
    if not licences:
        die("deny.toml has no [licenses] table")
    allow = re.search(r"(?ms)^\s*allow\s*=\s*\[(.*?)\]", licences.group(1))
    if not allow:
        die("deny.toml's [licenses] has no allow list")
    allowed = set(re.findall(r'"([^"]+)"', allow.group(1)))
    exceptions = set()
    for crate, inner in re.findall(r'crate\s*=\s*"([^"]+)"\s*,\s*allow\s*=\s*\[(.*?)\]', licences.group(1), re.S):
        for licence in re.findall(r'"([^"]+)"', inner):
            exceptions.add((crate, licence))

    with open(about_toml, encoding="utf-8") as handle:
        about_text = re.sub(r"(?m)#.*$", "", handle.read())
    top = about_text.split("\n[", 1)[0]
    ours = re.search(r"(?ms)^\s*accepted\s*=\s*\[(.*?)\]", top)
    if not ours:
        die("core/about.toml has no accepted list")
    taken = set(re.findall(r'"([^"]+)"', ours.group(1)))
    ours_exceptions = set()
    for crate, body in re.findall(r"(?ms)^\[([A-Za-z0-9_-]+)\]\s*$(.*?)(?=^\[|\Z)", about_text):
        inner = re.search(r"(?ms)^\s*accepted\s*=\s*\[(.*?)\]", body)
        if inner:
            for licence in re.findall(r'"([^"]+)"', inner.group(1)):
                ours_exceptions.add((crate, licence))

    problems = []
    for licence in sorted(taken - allowed):
        problems.append("core/about.toml accepts %s, which deny.toml does not allow" % licence)
    for licence in sorted(allowed - taken):
        problems.append("deny.toml allows %s, which core/about.toml does not accept" % licence)
    for crate, licence in sorted(ours_exceptions - exceptions):
        problems.append("core/about.toml accepts %s for %s, which deny.toml does not" % (licence, crate))
    for crate, licence in sorted(exceptions - ours_exceptions):
        problems.append("deny.toml allows %s for %s, which core/about.toml does not" % (licence, crate))
    if problems:
        die("the two licence lists differ:\n  " + "\n  ".join(problems))


def check(out_path):
    try:
        with open(out_path, encoding="utf-8") as handle:
            notices = json.load(handle)
    except (OSError, ValueError) as error:
        die("%s cannot be read: %s" % (out_path, error))
    crates = notices.get("crates") or []
    texts = notices.get("texts") or []
    if notices.get("format") != FORMAT:
        die("the notices are in a format this check does not know")
    if not any(crate.get("name") == ALWAYS for crate in crates):
        die("%s is not among the crates" % ALWAYS)
    for crate in crates:
        if not crate.get("texts"):
            die("%s has no licence text" % crate.get("name"))
        for index in crate["texts"]:
            if not 0 <= index < len(texts) or not texts[index].get("text"):
                die("%s names a licence text that is not there" % crate.get("name"))
        if "MPL" in crate.get("licence", "") and not crate.get("source", "").startswith("http"):
            die("%s is under MPL-2.0 and its source address is missing" % crate.get("name"))
    for text in texts:
        if REFUSED.search(text.get("licence", "")):
            die("a %s notice is in the app" % text.get("licence"))
    print("%d crates, %d licence texts" % (len(crates), len(texts)))


def main(argv):
    if len(argv) == 4 and argv[1] == "write":
        write(argv[2], argv[3])
    elif len(argv) == 4 and argv[1] == "accepted":
        accepted(argv[2], argv[3])
    elif len(argv) == 3 and argv[1] == "check":
        check(argv[2])
    else:
        die("usage: notices.py write ABOUT_JSON OUT | accepted ABOUT_TOML DENY_TOML | check OUT")


if __name__ == "__main__":
    main(sys.argv)
