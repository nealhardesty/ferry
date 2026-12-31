#!/usr/bin/env bash
# Did Ferry crash on this simulator? A crash in the midst of an interface
# test need not fail it, or fails it with other words (SPEC §27, 2026-12-30).
#
#   crashes.sh SIMULATOR SINCE    names Ferry's crash reports of that
#                                 simulator since then (seconds, date +%s),
#                                 and fails if there is one
#
# CRASH_REPORTS is where macOS keeps them, also for simulators.
set -euo pipefail
udid="${1:?which simulator}"
since="${2:?since when}"
dir="${CRASH_REPORTS:-$HOME/Library/Logs/DiagnosticReports}"
found=0
for file in "$dir"/Ferry-*.ips "$dir"/FerryWidgets-*.ips "$dir"/FerryShare-*.ips; do
    [ -f "$file" ] || continue
    [ "$(stat -f %m "$file")" -ge "$since" ] || continue
    grep -q "$udid" "$file" || continue
    [ "$found" = 1 ] || echo "Ferry crashed during the tests:" >&2
    found=1
    echo "    $file" >&2
    # Where: the first lines of Ferry's own code.
    python3 - "$file" >&2 <<'PY' || true
import json, sys
body = json.loads(open(sys.argv[1]).read().split("\n", 1)[1])
images = body["usedImages"]
for thread in body["threads"]:
    if not thread.get("triggered"):
        continue
    own = [f for f in thread["frames"] if (images[f["imageIndex"]].get("name") or "").startswith("Ferry")]
    for frame in own[:4]:
        print("        %s %s:%s" % (frame.get("symbol", "?"), frame.get("sourceFile", "?"), frame.get("sourceLine", "?")))
PY
done
[ "$found" = 0 ]
