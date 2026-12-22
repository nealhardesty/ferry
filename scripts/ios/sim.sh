#!/usr/bin/env bash
# Chooses a simulator and prints its identifier.
#
#   sim.sh [NAME]
#
# With a name (DEVICE=), the simulator of that name on the newest runtime
# that can run the app. Without one, an iPhone on the newest runtime. The
# app needs iOS $IOS_DEPLOYMENT_TARGET or later, and a Mac may also hold
# older runtimes with simulators of the same name, so a name alone is not
# enough for xcodebuild.
set -euo pipefail
# shellcheck source=scripts/ios/common.sh
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"

need_mac
name="${1:-}"

found="$(xcrun simctl list devices available -j | WANT="$name" MIN="$IOS_DEPLOYMENT_TARGET" python3 -c '
import json, os, re, sys

want = os.environ["WANT"]
minimum = tuple(int(p) for p in os.environ["MIN"].split("."))
best = None
for runtime, devices in json.load(sys.stdin)["devices"].items():
    m = re.search(r"SimRuntime\.iOS-(\d+)-(\d+)", runtime)
    if not m:
        continue
    version = (int(m.group(1)), int(m.group(2)))
    if version < minimum:
        continue
    for index, device in enumerate(devices):
        if want and device["name"] != want:
            continue
        if not want and not device["name"].startswith("iPhone"):
            continue
        # Newest runtime first; within it, the first listed (the flagship).
        rank = (version, -index)
        if best is None or rank > best[0]:
            best = (rank, device["udid"], device["name"], version)
if best:
    print(best[1], "%s (iOS %d.%d)" % (best[2], best[3][0], best[3][1]), sep="\t")
')"

if [ -z "$found" ]; then
    if [ -n "$name" ]; then
        die "no simulator named '$name' runs iOS $IOS_DEPLOYMENT_TARGET or later. See: xcrun simctl list devices available"
    fi
    die "no iPhone simulator runs iOS $IOS_DEPLOYMENT_TARGET or later. Install the runtime: xcodebuild -downloadPlatform iOS"
fi
printf '%s\n' "$found"
