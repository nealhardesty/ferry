#!/usr/bin/env python3
"""make words-check: one plain word per thing, in everything a person reads.

README.md ("Words Ferry uses") has the glossary. scripts/words/retired.tsv
lists the words that were retired for it, each with what to write instead,
and this script fails when one of them is found in:

1. the keys of the app's string catalogues (apple/**/Localizable.xcstrings):
   the English text is the key, so the keys are every string the app, the
   share extension and the widget can show;
2. the Help pages (apple/Ferry/Features/Handbook/Pages/*.md, android/app/src/main/assets/help/*.md);
3. README.md and docs/guides/ (Markdown and HTML);
4. the Android app's strings (android/app/src/main/res/values/strings*.xml).

Code blocks and code spans are not read: a command or a flag is not prose
(the command line keeps its names; SPEC §24.3). scripts/words/allowed.txt
lists the few phrases in which a retired word is something else.

    check-words.py <root>            check everything
    check-words.py <root> <file>...  check only these files

Standard library only. Exits 1 when anything is found, listing every place.
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path
from xml.etree import ElementTree

WORDS = Path("scripts/words")
CATALOGUES = [
    "apple/Ferry/Resources/Localizable.xcstrings",
    "apple/FerryShare/Localizable.xcstrings",
    "apple/FerryWidgets/Localizable.xcstrings",
]
PAGES = ["apple/Ferry/Features/Handbook/Pages", "android/app/src/main/assets/help"]
PROSE = ["README.md", "docs/guides"]
ANDROID = "android/app/src/main/res/values"
# In README the section that defines the working words has to name them.
WORKING_WORDS = re.compile(r"^The specification and the code have a few working words")


def rules(root: Path) -> list[tuple[re.Pattern[str], str, str]]:
    out = []
    for number, line in enumerate((root / WORDS / "retired.tsv").read_text(encoding="utf-8").splitlines(), 1):
        if not line.strip() or line.startswith("#"):
            continue
        if "\t" not in line:
            sys.exit(f"ferry: scripts/words/retired.tsv:{number}: no tab between the pattern and what to write instead")
        pattern, instead = line.split("\t", 1)
        try:
            out.append((re.compile(pattern), pattern, instead.strip()))
        except re.error as error:
            sys.exit(f"ferry: scripts/words/retired.tsv:{number}: {error}")
    return out


def allowed(root: Path) -> list[str]:
    lines = (root / WORDS / "allowed.txt").read_text(encoding="utf-8").splitlines()
    # Longest first, so a phrase is blanked before a shorter one inside it.
    return sorted((line for line in lines if line.strip() and not line.startswith("#")), key=len, reverse=True)


def catalogue(path: Path) -> list[tuple[str, str]]:
    strings = json.loads(path.read_text(encoding="utf-8")).get("strings", {})
    return [(f"{path.name} key", key) for key in sorted(strings)]


def markdown(path: Path) -> list[tuple[str, str]]:
    out, fenced, off = [], False, False
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if line.lstrip().startswith("```"):
            fenced = not fenced
            continue
        # A part written for people who build Ferry, not for people who use
        # it, says so: <!-- words-check: off --> ... <!-- words-check: on -->.
        switch = re.fullmatch(r"\s*<!--\s*words-check:\s*(on|off)\s*-->\s*", line)
        if switch:
            off = switch.group(1) == "off"
            continue
        if fenced or off or WORKING_WORDS.match(line):
            continue
        # Code spans, link addresses and image addresses are not prose.
        line = re.sub(r"`[^`]*`", " ", line)
        line = re.sub(r"\]\([^)]*\)", "]", line)
        line = re.sub(r"<img[^>]*>", " ", line)
        line = re.sub(r"<?https?://[^\s>)]+>?", " ", line)
        out.append((f"line {number}", line))
    return out


def html(path: Path) -> list[tuple[str, str]]:
    text = path.read_text(encoding="utf-8")
    # Scripts and styles are code; what is left between tags is what is read.
    text = re.sub(r"(?is)<(script|style)\b.*?</\1>", lambda m: "\n" * m.group(0).count("\n"), text)
    out = []
    for number, line in enumerate(text.splitlines(), 1):
        out.append((f"line {number}", re.sub(r"<[^>]*>", " ", line)))
    return out


def android(path: Path) -> list[tuple[str, str]]:
    """Every string and plural, with Android's escapes undone."""
    out = []
    for entry in ElementTree.parse(path).getroot():
        for part in [entry, *entry.iter("item")]:
            text = " ".join("".join(part.itertext()).split())
            text = re.sub(r"\\(['\"@?])", r"\1", text)
            if text and (part is not entry or entry.tag == "string"):
                out.append((entry.get("name", "?"), text))
    return out


def read(path: Path) -> list[tuple[str, str]]:
    if path.suffix == ".xml":
        return android(path)
    if path.suffix == ".xcstrings":
        return catalogue(path)
    if path.suffix in (".html", ".htm"):
        return html(path)
    return markdown(path)


def everything(root: Path) -> list[Path]:
    files = [root / name for name in CATALOGUES] + sorted((root / ANDROID).glob("strings*.xml"))
    for folder in PAGES:
        files += sorted((root / folder).glob("*.md"))
    for name in PROSE:
        path = root / name
        files += sorted(p for p in path.rglob("*") if p.suffix in (".md", ".html")) if path.is_dir() else [path]
    return [path for path in files if path.exists()]


def main() -> int:
    root = Path(sys.argv[1] if len(sys.argv) > 1 else ".").resolve()
    files = [Path(arg).resolve() for arg in sys.argv[2:]] or everything(root)
    retired, phrases = rules(root), allowed(root)
    found = 0
    for path in files:
        for where, text in read(path):
            blanked = text
            for phrase in phrases:
                blanked = blanked.replace(phrase, " " * len(phrase))
            for pattern, source, instead in retired:
                match = pattern.search(blanked)
                if match:
                    found += 1
                    shown = text if len(text) <= 140 else text[:137] + "..."
                    print(f"{path.relative_to(root)}: {where}: “{match.group(0)}” in: {shown.strip()}")
                    print(f"    write instead: {instead}")
    if found:
        print(f"ferry: {found} retired word(s) in what a person reads. The glossary is in README.md, "
              "“Words Ferry uses”; the list is scripts/words/retired.tsv.", file=sys.stderr)
        return 1
    print(f"No retired words in {len(files)} files.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
