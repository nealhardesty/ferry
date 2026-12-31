#!/usr/bin/env bash
# make ios-build, ios-run, ios-test, ios-screenshot.
#
#   app.sh build        builds the app for a simulator; with DEVICE=generic,
#                       for a device, unsigned (proves the device slice links)
#   app.sh run          builds, boots the simulator, installs and launches
#   app.sh test         unit tests and the interface smoke test
#   app.sh screenshot   launches straight into a screen and saves a picture
#
# From the environment: DEVICE (a simulator's name, or "generic"),
# CONFIG (debug|release), ONLY (one test target or Target/Class/test), TIMES (run each test that many times), SCREEN (settings|about|diagnostics), OUT (a path),
# SHARDS (for test: that many simulators at once, by shards.sh),
# VERBOSE=1 for xcodebuild's full output.
#
# The project and the core's package must exist: the make targets see to it.
set -euo pipefail
# shellcheck source=scripts/ios/common.sh
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"

need_mac
action="${1:-build}"
DEVICE="${DEVICE:-}"
case "${CONFIG:-debug}" in
debug) configuration="Debug" ;;
release) configuration="Release" ;;
*) die "CONFIG must be debug or release" ;;
esac

[ -d "$PROJECT" ] || die "apple/Ferry.xcodeproj is missing. Run make ios-project."

simulator() {
    local line
    line="$("$ROOT/scripts/ios/sim.sh" "$DEVICE")"
    UDID="${line%%	*}"
    SIM_NAME="${line#*	}"
}

app_path() {
    echo "$DERIVED/Build/Products/$configuration-iphonesimulator/Ferry.app"
}

boot() {
    xcrun simctl bootstatus "$UDID" -b >/dev/null
}

case "$action" in
build)
    if [ "$DEVICE" = "generic" ]; then
        say "Building Ferry for a device, unsigned ($configuration)"
        xcb -configuration "$configuration" -destination "generic/platform=iOS" \
            CODE_SIGNING_ALLOWED=NO build
        echo "Built $DERIVED/Build/Products/$configuration-iphoneos/Ferry.app (unsigned: it cannot be installed)"
    else
        simulator
        say "Building Ferry for $SIM_NAME ($configuration)"
        xcb -configuration "$configuration" -destination "platform=iOS Simulator,id=$UDID" build
        echo "Built $(app_path)"
    fi
    ;;
run)
    simulator
    say "Building Ferry for $SIM_NAME ($configuration)"
    xcb -configuration "$configuration" -destination "platform=iOS Simulator,id=$UDID" build
    say "Starting $SIM_NAME"
    boot
    if [ -z "${HEADLESS:-}" ]; then open -a Simulator --args -CurrentDeviceUDID "$UDID" || true; fi
    xcrun simctl install "$UDID" "$(app_path)"
    xcrun simctl launch "$UDID" "$FERRY_BUNDLE_ID"
    echo "Ferry is running on $SIM_NAME."
    ;;
test)
    # SHARDS=2: the same tests divided between two simulators.
    if [ "${SHARDS:-1}" != 1 ]; then exec "$ROOT/scripts/ios/shards.sh" test; fi
    simulator
    say "Testing Ferry on $SIM_NAME"
    result="$BUILD_DIR/test.xcresult"
    rm -rf "$result"
    # ONLY may name several, with commas between them.
    only=""
    if [ -n "${ONLY:-}" ]; then
        old_ifs="$IFS"
        IFS=","
        for one in $ONLY; do only="$only -only-testing:$one"; done
        IFS="$old_ifs"
    fi
    # A simulator that has never shown a keyboard lays an introduction to
    # swipe typing over it and swallows the first keys an interface test
    # types (SPEC §27). Say it has been seen.
    boot
    xcrun simctl spawn "$UDID" defaults write com.apple.keyboard.preferences \
        DidShowContinuousPathIntroduction -bool true >/dev/null 2>&1 || true
    # SHOTS=<folder>: the interface tests also save their pictures there.
    if [ -n "${SHOTS:-}" ]; then
        mkdir -p "$SHOTS"
        export TEST_RUNNER_FERRY_SHOTS="$SHOTS"
    fi
    # A hosted runner is given more patience (FerryUITests/Patience.swift).
    if [ -n "${CI:-}" ]; then export TEST_RUNNER_CI="$CI"; fi
    # TIMES=<n>: every chosen test n times over, each of which must pass.
    # For a test of something that used to fail now and then.
    times=""
    if [ -n "${TIMES:-}" ]; then times="-test-iterations $TIMES"; fi
    # A test that has not ended in thirty minutes is stopped and fails by
    # name. Without this one hung test holds the whole run for ever: a tap
    # on a key of the simulator's keyboard once never returned (SPEC §27).
    # The longest tests, the audits of every screen, take a few minutes.
    since="$(date +%s)"
    # shellcheck disable=SC2086  # $only and $times are empty or whole words
    xcb -configuration Debug -destination "platform=iOS Simulator,id=$UDID" \
        -resultBundlePath "$result" -parallel-testing-enabled NO \
        -test-timeouts-enabled YES -default-test-execution-time-allowance 1800 \
        -maximum-test-execution-time-allowance 1800 $only $times test || {
        "$ROOT/scripts/ios/test-failures.sh" "$result" || true
        "$ROOT/scripts/ios/crashes.sh" "$UDID" "$since" || true
        die "tests failed. Open ${result#"$ROOT"/} in Xcode for the details."
    }
    # macOS writes a crash report a few seconds after the crash.
    sleep 5
    "$ROOT/scripts/ios/crashes.sh" "$UDID" "$since" || die "Ferry crashed, though no test failed."
    # How many ran, in the result's own count. A run in which nothing ran
    # has proven nothing: a misspelt ONLY matches no test, and xcodebuild
    # calls that a success (SPEC §27).
    counts="$(xcrun xcresulttool get test-results summary --path "$result" 2>/dev/null |
        python3 -c 'import json, sys
d = json.load(sys.stdin)
print(d.get("passedTests", 0), d.get("failedTests", 0), d.get("skippedTests", 0), d.get("totalTestCount", 0))' 2>/dev/null)" ||
        counts=""
    if [ -n "$counts" ]; then
        # shellcheck disable=SC2086  # four numbers, split on purpose
        set -- $counts
        [ "$4" -gt 0 ] || die "no test ran${ONLY:+: nothing matches ONLY=$ONLY}."
        echo "Tests passed: $1 passed, $2 failed, $3 skipped${TIMES:+ (each run $TIMES times)}. Results: ${result#"$ROOT"/}"
    else
        echo "Tests passed (the result bundle gave no count). Results: ${result#"$ROOT"/}"
    fi
    ;;
screenshot)
    simulator
    screen="${SCREEN:-about}"
    out="${OUT:-$ROOT/dist/ios/screenshot-$screen.png}"
    [ -d "$(app_path)" ] || die "the app is not built. Run make ios-build."
    mkdir -p "$(dirname "$out")"
    say "Taking a picture of $screen on $SIM_NAME"
    boot
    xcrun simctl install "$UDID" "$(app_path)"
    xcrun simctl terminate "$UDID" "$FERRY_BUNDLE_ID" >/dev/null 2>&1 || true
    xcrun simctl launch "$UDID" "$FERRY_BUNDLE_ID" -FerryOpen "$screen" >/dev/null
    # Long enough for the launch animation and the sheet to settle.
    sleep "${SETTLE:-6}"
    xcrun simctl io "$UDID" screenshot "$out" >/dev/null
    echo "Wrote $out"
    ;;
*)
    die "usage: app.sh build|run|test|screenshot"
    ;;
esac
