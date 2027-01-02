#!/usr/bin/env python3
"""The licence notices in the packages of the `ferry` command, as text.

    notices.py NOTICES_JSON LIBGIT2 OUT   from what scripts/ios/notices.py
                                          wrote, and libgit2's own notice
"""

import json
import sys


def main(source, libgit2, out):
    with open(source, encoding="utf-8") as file:
        notices = json.load(file)
    crates, texts = notices["crates"], notices["texts"]
    lines = ["Ferry is under the Apache License 2.0 (LICENSE). These are in it too:", ""]
    for crate in crates:
        numbers = ", ".join(str(n + 1) for n in crate["texts"])
        lines.append("%(name)s %(version)s: %(licence)s" % crate)
        lines.append("    %s (text %s)" % (crate["source"], numbers))
    with open(libgit2, encoding="utf-8") as file:
        own = file.read().strip()
    lines += ["libgit2: GPL-2.0 with a linking exception", "    https://github.com/libgit2/libgit2 (last text)"]
    for number, text in enumerate(texts, 1):
        lines += ["", "=" * 72, "%d. %s" % (number, text["name"]), "=" * 72, "", text["text"].strip()]
    lines += ["", "=" * 72, "libgit2", "=" * 72, "", own, ""]
    with open(out, "w", encoding="utf-8") as file:
        file.write("\n".join(lines))


if __name__ == "__main__":
    main(*sys.argv[1:])
