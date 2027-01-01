#!/usr/bin/env python3
"""make android-help-changes: which of the iPhone's Help pages changed since Android's were written from them.

    help_changes.py ROOT            lists them, with what changed
    help_changes.py ROOT PAGE...    says that these were read, and Android's page is right again (all: every page)

Android has pages of its own (android/app/src/main/assets/help), because what a page says about one system is often
not so on the other. This keeps them from growing apart unseen. help-read.json beside it holds, for each iPhone page,
the commit in which it was last read for Android. It only tells: a page that changed there is no fault in a build.

Standard library and git only.
"""

from __future__ import annotations

import json
import subprocess
import sys
from pathlib import Path

PAGES = "apple/Ferry/Features/Handbook/Pages"
ANDROID = "android/app/src/main/assets/help"


def git(root: Path, *args: str) -> str:
    return subprocess.run(["git", "-C", str(root), *args], capture_output=True, text=True, check=True).stdout


def main() -> int:
    root = Path(sys.argv[1]).resolve()
    record = Path(__file__).with_name("help-read.json")
    read: dict[str, str] = json.loads(record.read_text(encoding="utf-8")) if record.exists() else {}
    there = {path.stem.removeprefix("handbook-"): path for path in sorted((root / PAGES).glob("handbook-*.md"))}
    asked = sys.argv[2:]
    if asked:
        for page in there if asked == ["all"] else asked:
            if page not in there:
                sys.exit(f"ferry: the iPhone has no page “{page}”. It has: {', '.join(there)}")
            read[page] = git(root, "log", "-1", "--format=%H", "--", str(there[page].relative_to(root))).strip()
        record.write_text(json.dumps(dict(sorted(read.items())), indent=2) + "\n", encoding="utf-8")
        print(f"Noted in {record.relative_to(root)}.")
        return 0
    changed = 0
    for page, path in there.items():
        name = str(path.relative_to(root))
        since = read.get(page)
        if since is None:
            changed += 1
            print(f"{page}: new on the iPhone, and never read for Android")
            continue
        try:
            difference = git(root, "diff", "--stat", "-p", "--unified=0", "--word-diff=plain", since, "--", name)
        except subprocess.CalledProcessError:
            difference = f"(the commit {since[:10]} is not in this copy of the repository)\n"
        if difference:
            changed += 1
            own = f"{ANDROID}/{page}.md"
            print(f"{page}: changed since {since[:10]}. Android's: {own if (root / own).exists() else 'iphone.md names it'}")
            print("    " + difference.rstrip().replace("\n", "\n    "))
    for page in sorted(read.keys() - there.keys()):
        changed += 1
        print(f"{page}: gone from the iPhone")
    print(f"{changed} of {len(there)} pages to read." if changed else f"All {len(there)} pages were read as they are now.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
