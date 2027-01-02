#!/usr/bin/env python3
"""The licence notices of the Kotlin and Java libraries in the Android app.

    notices.py write TSV LICENCES OUT   from Gradle's list (:app:libraryList:
                                        name, version, file, then its POM and
                                        the POM's parents) and the standard
                                        texts in LICENCES
    notices.py libgit2 COPYING LOCK CORE  adds libgit2, a C library cargo-about cannot see, to the core's list
    notices.py check APK                what make android-verify asks of an APK

The file has the form of the core's (scripts/ios/notices.py). A library whose
licence is not known here stops the build: it is a decision (ARCHITECTURE §14).
"""

import io
import json
import re
import sys
import xml.etree.ElementTree as ET
import zipfile

FORMAT = 1
APACHE = re.compile(r"apache", re.I)
ALWAYS = {"core.json": "tokio", "libraries.json": "org.jetbrains.kotlin:kotlin-stdlib"}
JNA = "net.java.dev.jna:jna"
OWN = re.compile(r"^META-INF/(?:.*/)?(NOTICE|LICENSE|COPYRIGHT)(\.(txt|md))?$", re.I)
SYMBOLS = {
    "name": "Material Symbols",
    "version": "",
    "licence": "Apache-2.0",
    "source": "https://github.com/google/material-design-icons",
}
LIBFFI = {
    "name": "libffi, part of JNA",
    "version": "",
    "licence": "MIT",
    "source": "https://github.com/libffi/libffi",
}
# The one library under the LGPL (SPEC §22.2). Its licence asks for its whole text, for a word that the library is
# there, and for a way to use the app with a changed one.
SORA = "io.github.rosemoe:editor"
LGPL = "LGPL-2.1"

# The GPL alone is never linked (ARCHITECTURE §14). libgit2's authors add a permission to link it into any program.
EXCEPTION = "GPL-2.0 with a linking exception"
LIBGIT2 = {
    "name": "libgit2",
    "licence": EXCEPTION,
    "source": "https://github.com/libgit2/libgit2",
}


def die(text):
    sys.stderr.write("error: " + text + "\n")
    sys.exit(1)


def child(node, name):
    return [n for n in node if n.tag.split("}")[-1] == name]


def said(node, *names):
    for name in names:
        found = child(node, name) if node is not None else []
        node = found[0] if found else None
    return (node.text or "").strip() if node is not None else ""


def own_texts(path):
    """The notices a library carries inside itself, which Apache-2.0 asks to be passed on."""
    texts = []

    def look(archive):
        for name in sorted(archive.namelist()):
            if OWN.match(name):
                texts.append(archive.read(name).decode("utf-8", "replace").replace("\r\n", "\n").strip("\n"))
            elif name == "classes.jar":
                with zipfile.ZipFile(io.BytesIO(archive.read(name))) as inner:
                    look(inner)

    with zipfile.ZipFile(path) as archive:
        look(archive)
    return [text for text in texts if text]


def write(tsv, licences, out):
    texts = []

    def place(licence, name, text):
        entry = {"licence": licence, "name": name, "text": text}
        if entry not in texts:
            texts.append(entry)
        return texts.index(entry)

    def standard(name):
        with open("%s/%s.txt" % (licences, name), encoding="utf-8") as handle:
            return handle.read().strip("\n")

    apache = place("Apache-2.0", "Apache License 2.0", standard("Apache-2.0"))
    listed = []
    with open(tsv, encoding="utf-8") as handle:
        rows = [line.rstrip("\n").split("\t") for line in handle if line.strip()]
    for name, version, path, *poms in rows:
        offered, source = [], ""
        for pom in poms:
            root = ET.parse(pom).getroot()
            for block in child(root, "licenses"):
                offered += [said(one, "name") + " " + said(one, "url") for one in child(block, "license")]
            source = source or said(root, "scm", "url") or said(root, "url")
            if offered:
                break
        if name == SORA and any(re.search(r"LGPL|Lesser", one) for one in offered):
            listed.append(
                {
                    "name": name,
                    "version": version,
                    "licence": LGPL,
                    "source": "https://github.com/Rosemoe/sora-editor",
                    "texts": [place(LGPL, "Notice", standard("sora")), place(LGPL, "LGPL 2.1", standard(LGPL))],
                }
            )
            continue
        # Several are a choice, and Apache-2.0 is the one taken: JNA offers it beside the LGPL.
        if not any(APACHE.search(one) for one in offered):
            die("%s %s is under %s, which nobody has decided about" % (name, version, offered or "no stated licence"))
        own = [text for text in own_texts(path) if "TERMS AND CONDITIONS FOR USE" not in text]
        listed.append(
            {
                "name": name,
                "version": version,
                "licence": "Apache-2.0",
                "source": source if source.startswith("http") else "https://central.sonatype.com/artifact/" + name.replace(":", "/"),
                "texts": [place("Apache-2.0", "Notice", text) for text in own] + [apache],
            }
        )
        if name == JNA:
            listed.append(dict(LIBFFI, texts=[place("MIT", "MIT License", standard("libffi"))]))
    listed.append(dict(SYMBOLS, texts=[apache]))
    listed.sort(key=lambda one: one["name"].lower())
    problem = wrong("libraries.json", {"format": FORMAT, "crates": listed, "texts": texts})
    if problem:
        die(problem)
    with open(out, "w", encoding="utf-8") as handle:
        json.dump({"format": FORMAT, "crates": listed, "texts": texts}, handle, ensure_ascii=False, sort_keys=True)
        handle.write("\n")
    print("%d libraries, %d licence texts" % (len(listed), len(texts)))


def libgit2(copying, lock, core):
    """Its own licence, whole and unchanged, beside the Rust binding that carries it."""
    with open(lock, encoding="utf-8") as handle:
        found = re.search(r'name = "libgit2-sys"\nversion = "[^+"]+\+([^"]+)"', handle.read())
    if not found:
        die("the core no longer has libgit2-sys: remove libgit2 from the notices")
    with open(copying, encoding="utf-8") as handle:
        text = handle.read()
    with open(core, encoding="utf-8") as handle:
        notices = json.load(handle)
    notices["texts"].append({"licence": EXCEPTION, "name": "COPYING", "text": text})
    notices["crates"].append(dict(LIBGIT2, version=found.group(1), texts=[len(notices["texts"]) - 1]))
    notices["crates"].sort(key=lambda one: one["name"].lower())
    problem = wrong("core.json", notices)
    if problem:
        die(problem)
    with open(core, "w", encoding="utf-8") as handle:
        json.dump(notices, handle, ensure_ascii=False, sort_keys=True)
        handle.write("\n")


def wrong(name, notices):
    entries, texts = notices.get("crates") or [], notices.get("texts") or []
    if notices.get("format") != FORMAT:
        return "%s is in a form this check does not know" % name
    if not any(one.get("name") == ALWAYS[name] for one in entries):
        return "%s does not name %s" % (name, ALWAYS[name])
    for one in entries:
        if not one.get("texts") or not all(0 <= i < len(texts) and texts[i].get("text") for i in one["texts"]):
            return "%s: %s has no licence text" % (name, one.get("name"))
        if not one.get("source", "").startswith("http"):
            return "%s: %s does not say where its source is" % (name, one.get("name"))
    if name == "core.json":
        found = [one for one in entries if one.get("name") == "libgit2"]
        shown = "".join(texts[i]["text"] for one in found for i in one["texts"])
        if "LINKING EXCEPTION" not in shown or "GNU GENERAL PUBLIC LICENSE" not in shown:
            return "core.json does not have libgit2's whole licence"
    for one in entries:
        if one.get("licence") == LGPL:
            shown = "".join(texts[i]["text"] for i in one["texts"])
            if one["name"] != SORA or "use Ferry with your own version" not in shown or "END OF TERMS" not in shown:
                return "%s: %s is not under the LGPL as it asks to be" % (name, one["name"])
    for text in texts:
        if text.get("licence") == EXCEPTION and "LINKING EXCEPTION" in text["text"]:
            continue
        if text.get("licence") == LGPL:
            continue
        if re.search(r"GPL|SSPL", text.get("licence", "")):
            return "%s holds a %s notice" % (name, text["licence"])
    return None


def check(apk):
    counts = []
    with zipfile.ZipFile(apk) as archive:
        for name in sorted(ALWAYS):
            try:
                notices = json.loads(archive.read("assets/notices/" + name).decode("utf-8"))
            except (KeyError, ValueError):
                die("the APK has no licence notices (assets/notices/%s). Run make android-build." % name)
            problem = wrong(name, notices)
            if problem:
                die(problem)
            counts.append("%d in %s" % (len(notices["crates"]), name))
    print("licence notices: " + ", ".join(counts))


if __name__ == "__main__":
    if len(sys.argv) == 5 and sys.argv[1] == "write":
        write(*sys.argv[2:])
    elif len(sys.argv) == 5 and sys.argv[1] == "libgit2":
        libgit2(*sys.argv[2:])
    elif len(sys.argv) == 3 and sys.argv[1] == "check":
        check(sys.argv[2])
    else:
        die("usage: notices.py write TSV LICENCES OUT | libgit2 COPYING LOCK CORE | check APK")
