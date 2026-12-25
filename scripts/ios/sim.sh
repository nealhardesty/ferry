#!/usr/bin/env bash
# Chooses a simulator and prints its identifier.
#
#   sim.sh [NAME]
#
# With a name (DEVICE=), the simulator of that name on the newest runtime
# that can run the app. Without one, the simulator named by
# IOS_DEFAULT_SIMULATOR below, so that a laptop and CI test on the same
# screen: `simctl` lists devices in an order of its own, and "the first
# iPhone" was an iPhone 18 Pro here and an iPhone 18 Pro Max on the hosted
# runner, where a form that fitted one screen did not fit the other
# (SPEC §27). Only when no simulator has that name is another iPhone taken,
# the first by name, and the choice is said aloud. The
# app needs iOS $IOS_DEPLOYMENT_TARGET or later, and a Mac may also hold
# older runtimes with simulators of the same name, so a name alone is not
# enough for xcodebuild.
set -euo pipefail
# shellcheck source=scripts/ios/common.sh
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"

need_mac
name="${1:-}"
# The simulator every target uses unless DEVICE says otherwise.
IOS_DEFAULT_SIMULATOR="${IOS_DEFAULT_SIMULATOR:-iPhone 18 Pro}"

found="$(xcrun simctl list devices available -j | WANT="$name" DEFAULT="$IOS_DEFAULT_SIMULATOR" MIN="$IOS_DEPLOYMENT_TARGET" python3 -c '
import json, os, re, sys

want = os.environ["WANT"]
default = os.environ["DEFAULT"]
minimum = tuple(int(p) for p in os.environ["MIN"].split("."))
best = None
fallback = None
for runtime, devices in json.load(sys.stdin)["devices"].items():
    m = re.search(r"SimRuntime\.iOS-(\d+)-(\d+)", runtime)
    if not m:
        continue
    version = (int(m.group(1)), int(m.group(2)))
    if version < minimum:
        continue
    for device in devices:
        # The newest runtime that has the device asked for.
        if device["name"] == (want or default):
            if best is None or version > best[0]:
                best = (version, device["udid"], device["name"])
        # Otherwise an iPhone: newest runtime, then first by name. Never
        # by the order of the list, which differs from Mac to Mac.
        elif not want and device["name"].startswith("iPhone"):
            rank = (tuple(-part for part in version), device["name"])
            if fallback is None or rank < fallback[0]:
                fallback = (rank, version, device["udid"], device["name"])
if best is None and fallback is not None:
    sys.stderr.write("warning: no simulator is named %r; using %s instead. Tests are written for %s.\n" % (default, fallback[3], default))
    best = fallback[1:]
if best:
    print(best[1], "%s (iOS %d.%d)" % (best[2], best[0][0], best[0][1]), sep="\t")
')"

if [ -z "$found" ]; then
    if [ -n "$name" ]; then
        die "no simulator named '$name' runs iOS $IOS_DEPLOYMENT_TARGET or later. See: xcrun simctl list devices available"
    fi
    die "no iPhone simulator runs iOS $IOS_DEPLOYMENT_TARGET or later. Install the runtime: xcodebuild -downloadPlatform iOS"
fi
printf '%s\n' "$found"
