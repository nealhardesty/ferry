#!/usr/bin/env bash
# The iOS tests divided between simulators that run at once ("shards").
#
#   shards.sh test      builds once, then runs 2 shards at the same time
#                       on this Mac: make ios-test SHARDS=2
#
# and the same work in steps, for CI, where each shard has a machine of its
# own (.github/workflows/ci.yml):
#
#   shards.sh plan      builds for testing, lists the tests from the build,
#                       divides them into SHARDS, and packs what a shard needs
#   shards.sh shard K   runs shard K of that plan
#   shards.sh merge     adds the shards' reports up
#
#   shards.sh durations keeps how long each class took in the last whole run
#
# Whatever the way, the run passes only if every test xcodebuild lists in the
# built bundles ran exactly once and none failed: shards.py compares names.
#
# Every shard has a simulator made for it here and deleted when it ends, of
# the same model and system as the one DEVICE names. Simulators anyone else
# made are never booted, changed or shut down.
#
# From the environment: SHARDS, DEVICE, ONLY, TIMES, SHOTS, as for ios-test;
# REUSE=1 (test and plan) takes what the last sharded run built, without
# building again.
# Written to $BUILD_DIR/shards: plan.json, shard-K.xcresult, shard-K.log,
# report-K.json, summary.txt.
set -euo pipefail
# shellcheck source=scripts/ios/common.sh
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"

action="${1:-test}"
OUT="${BUILD_DIR:?}/shards"
PLAN="$OUT/plan.json"
PRODUCTS="${DERIVED:?}/Build/Products"
PACK="$OUT/products.tar.gz"
SHARDS_PY="$ROOT/scripts/ios/shards.py"
# The most shards on one Mac. Three were tried on 2026-12-28, 14 cores and
# 24 GB with other work going on: with five simulators booted in all, the load
# average passed 400 (704 was read) and 5 GB of swap was in use.
MAX_HERE=2
# The most simulators and Android emulators running on the Mac, everyone's
# together.
MAX_BOOTED=3
mkdir -p "$OUT"

# What this process started, so that it can end it, and only it.
MADE=""
RUNNING=""

# shellcheck disable=SC2329  # called by the trap
clean_up() {
    local status=$? pid udid file
    trap - EXIT INT TERM
    # The shards' own shells, then the xcodebuild each was waiting for.
    for pid in $RUNNING; do kill "$pid" 2>/dev/null || true; done
    for file in "$OUT/pid.$$".*; do
        [ -f "$file" ] || continue
        kill "$(cat "$file")" 2>/dev/null || true
        rm -f "${file:?}"
    done
    for udid in $MADE; do
        # A shard that ended has deleted its own.
        if grep -q "$udid" <<<"$(xcrun simctl list devices)"; then remove_simulator "$udid"; fi
    done
    exit "$status"
}
trap clean_up EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# Simulators of an earlier run that was killed outright: their names carry
# the process that made them, and that process is gone.
sweep() {
    xcrun simctl list devices | sed -n 's/^ *Ferry shard \([0-9][0-9]*\)\.[0-9]* (\([0-9A-F-]*\)).*/\1 \2/p' |
        while read -r pid udid; do
            if ! ps -p "$pid" >/dev/null 2>&1; then remove_simulator "$udid"; fi
        done
}

# choose: the simulator the tests are written for, as ios-test chooses it.
choose() {
    local line
    line="$("$ROOT/scripts/ios/sim.sh" "${DEVICE:-}")"
    MODEL_UDID="${line%%	*}"
    MODEL_NAME="${line#*	}"
}

# make_simulator K: a new one like the chosen one, in NEW.
make_simulator() {
    local kind
    kind="$(xcrun simctl list devices available -j | WANT="$MODEL_UDID" python3 -c '
import json, os, sys
for runtime, devices in json.load(sys.stdin)["devices"].items():
    for device in devices:
        if device["udid"] == os.environ["WANT"]:
            print(device["deviceTypeIdentifier"], runtime)')"
    [ -n "$kind" ] || die "simctl does not say what kind of simulator $MODEL_NAME is."
    # shellcheck disable=SC2086  # the model and the system, two words
    NEW="$(xcrun simctl create "Ferry shard $$.$1" $kind)"
    MADE="$MADE $NEW"
}

# wait_for_room N: until N more simulators may be booted here. An Android
# emulator is one qemu-system process, and counts too.
wait_for_room() {
    local booted told=""
    while :; do
        booted="$(xcrun simctl list devices booted | grep -c '(Booted)' || true)"
        # pgrep fails when there is none, which would end the script here.
        booted=$((booted + $( (pgrep qemu-system || true) | wc -l)))
        [ $((booted + $1)) -gt "$MAX_BOOTED" ] || return 0
        if [ -z "$told" ]; then
            note "$booted simulators and emulators are running. Waiting until $1 more fit under $MAX_BOOTED."
            told=1
        fi
        # In the background, so that a signal ends the wait at once.
        sleep 20 &
        wait $! || true
    done
}

# remove_simulator UDID: one made here, as soon as it is not needed.
remove_simulator() {
    xcrun simctl shutdown "$1" >/dev/null 2>&1 || true
    xcrun simctl delete "$1" >/dev/null 2>&1 || warn "could not delete the simulator $1"
}

boot() {
    xcrun simctl bootstatus "$1" -b >/dev/null
    # See app.sh: the introduction to swipe typing swallows the first keys.
    xcrun simctl spawn "$1" defaults write com.apple.keyboard.preferences \
        DidShowContinuousPathIntroduction -bool true >/dev/null 2>&1 || true
}

find_xctestrun() {
    XCTESTRUN="$(find "$PRODUCTS" -maxdepth 1 -name '*.xctestrun' 2>/dev/null | head -n 1)"
    [ -n "$XCTESTRUN" ] || die "nothing is built for testing in ${PRODUCTS#"$ROOT"/}."
}

build() {
    [ -d "$PROJECT" ] || die "apple/Ferry.xcodeproj is missing. Run make ios-project."
    say "Building Ferry and its tests for $MODEL_NAME"
    # One, so that there is no question which is meant.
    rm -f "${PRODUCTS:?}"/*.xctestrun
    xcb -configuration Debug -destination "platform=iOS Simulator,id=$MODEL_UDID" build-for-testing ||
        die "the build failed."
    # A build on GitHub once came without it and without a word (2026-12-30),
    # and hours of tests ran on an app that Shortcuts would not know.
    [ -d "$PRODUCTS/Debug-iphonesimulator/Ferry.app/Metadata.appintents" ] ||
        die "the build has no Metadata.appintents, so Ferry's actions would be missing in Shortcuts. Build again from nothing."
}

# list_tests UDID: xcodebuild's own list, narrowed by ONLY.
list_tests() {
    local one udid="$1" old_ifs="$IFS"
    set -- -enumerate-tests -test-enumeration-style flat -test-enumeration-format json \
        -test-enumeration-output-path "$OUT/enumerated.json"
    IFS=","
    for one in ${ONLY:-}; do set -- "$@" "-only-testing:$one"; done
    IFS="$old_ifs"
    rm -f "${OUT:?}/enumerated.json"
    if ! xcodebuild test-without-building -xctestrun "$XCTESTRUN" -derivedDataPath "$OUT/derived-0" \
        -destination "platform=iOS Simulator,id=$udid" "$@" >"$OUT/enumerate.log" 2>&1 ||
        [ ! -s "$OUT/enumerated.json" ]; then
        tail -n 20 "$OUT/enumerate.log" >&2
        die "xcodebuild could not list the tests."
    fi
}

# run_shard K UDID: every class of the shard, and its report. The answer is
# in the report: a failed test does not end this with an error.
run_shard() {
    local number="$1" udid="$2" name status=0 pid started=$SECONDS since
    since="$(date +%s)"
    local result="$OUT/shard-$1.xcresult" log="$OUT/shard-$1.log"
    boot "$udid"
    # The same limits as app.sh: a test that hangs fails by name.
    set -- -parallel-testing-enabled NO \
        -test-timeouts-enabled YES -default-test-execution-time-allowance 1800 \
        -maximum-test-execution-time-allowance 1800
    if [ -n "${TIMES:-}" ]; then set -- "$@" -test-iterations "$TIMES"; fi
    while IFS= read -r name; do set -- "$@" "-only-testing:$name"; done <"$OUT/only-$number.txt"
    xcodebuild test-without-building -xctestrun "$XCTESTRUN" -derivedDataPath "$OUT/derived-$number" \
        -destination "platform=iOS Simulator,id=$udid" -resultBundlePath "$result" "$@" >"$log" 2>&1 &
    pid=$!
    echo "$pid" >"$OUT/pid.$$.$number"
    wait "$pid" || status=$?
    rm -f "${OUT:?}/pid.$$.$number"
    # macOS writes a crash report a few seconds after the crash.
    sleep 5
    if ! "$ROOT/scripts/ios/crashes.sh" "$udid" "$since" && [ "$status" = 0 ]; then status=70; fi
    remove_simulator "$udid"
    python3 "$SHARDS_PY" report "$PLAN" "$number" "$result" "$status" "$OUT/report-$number.json"
    echo "shard $number took $(((SECONDS - started) / 60)) min $(((SECONDS - started) % 60)) s"
}

# forget_shard K: what an earlier run left, so that it cannot be counted.
forget_shard() {
    rm -rf "${OUT:?}/shard-$1.xcresult" "${OUT:?}/derived-$1"
    rm -f "${OUT:?}/shard-$1.log" "${OUT:?}/report-$1.json" "${OUT:?}/only-$1.txt"
}

forget_all() {
    local file number
    for file in "$OUT"/report-*.json "$OUT"/only-*.txt "$OUT"/shard-*.log "$OUT"/shard-*.xcresult; do
        [ -e "$file" ] || continue
        number="${file##*-}"
        forget_shard "${number%%.*}"
    done
    rm -f "${PLAN:?}" "${OUT:?}/summary.txt"
}

shots() {
    if [ -n "${SHOTS:-}" ]; then
        mkdir -p "$SHOTS"
        export TEST_RUNNER_FERRY_SHOTS="$SHOTS"
    fi
    # A hosted runner is given more patience (FerryUITests/Patience.swift).
    if [ -n "${CI:-}" ]; then export TEST_RUNNER_CI="$CI"; fi
}

plan_shards() {
    ONLY="${ONLY:-}" python3 "$SHARDS_PY" plan "$OUT/enumerated.json" "$PLAN" "$1"
    COUNT="$(python3 -c 'import json, sys; print(len(json.load(open(sys.argv[1]))["shards"]))' "$PLAN")"
}

merge() {
    local status=0
    [ -f "$PLAN" ] || die "there is no plan at ${PLAN#"$ROOT"/}: nothing says what should have run."
    say "All shards together"
    python3 "$SHARDS_PY" merge "$PLAN" "$OUT" >"$OUT/summary.txt" || status=$?
    # The skipped are in the file; here, only that there are some.
    grep -v '^skipped ' "$OUT/summary.txt" || true
    [ "$status" = 0 ] || die "tests failed, or not every test ran. ${OUT#"$ROOT"/} has each shard's log and result bundle."
    echo "Tests passed. Results, and the skipped tests by name: ${OUT#"$ROOT"/}/summary.txt"
}

case "${SHARDS:-1}" in
'' | *[!0-9]* | 0) die "SHARDS must be a number from 1 up." ;;
esac

case "$action" in
test)
    need_mac
    [ "${SHARDS:-1}" -le "$MAX_HERE" ] ||
        die "SHARDS=$SHARDS is too many simulators for one Mac. The most is $MAX_HERE."
    started=$SECONDS
    sweep
    choose
    if [ -z "${REUSE:-}" ]; then build; fi
    find_xctestrun
    forget_all
    shots
    say "Dividing the tests"
    wait_for_room "${SHARDS:-1}"
    make_simulator 1
    first="$NEW"
    boot "$first"
    list_tests "$first"
    plan_shards "${SHARDS:-1}"
    devices="$first"
    number=2
    while [ "$number" -le "$COUNT" ]; do
        make_simulator "$number"
        devices="$devices $NEW"
        number=$((number + 1))
    done
    say "Testing on $COUNT simulator(s) like $MODEL_NAME. Follow one: tail -f ${OUT#"$ROOT"/}/shard-1.log"
    number=0
    for udid in $devices; do
        number=$((number + 1))
        python3 "$SHARDS_PY" args "$PLAN" "$number" >"$OUT/only-$number.txt"
        run_shard "$number" "$udid" &
        RUNNING="$RUNNING $!"
    done
    # A shard that fell over leaves no report, and merge says so.
    for pid in $RUNNING; do wait "$pid" || true; done
    RUNNING=""
    echo "Took $(((SECONDS - started) / 60)) min $(((SECONDS - started) % 60)) s, the build included."
    merge
    ;;
plan)
    need_mac
    sweep
    choose
    if [ -z "${REUSE:-}" ]; then build; fi
    find_xctestrun
    forget_all
    wait_for_room 1
    make_simulator 1
    boot "$NEW"
    list_tests "$NEW"
    remove_simulator "$NEW"
    plan_shards "${SHARDS:-1}"
    # [1, 2, …], for the workflow's matrix.
    python3 -c 'import sys; print(list(range(1, int(sys.argv[1]) + 1)))' "$COUNT" >"$OUT/matrix.json"
    say "Packing what a shard needs"
    # Not the libraries and modules that only the compiler reads.
    (cd "$PRODUCTS" && find . -maxdepth 3 \( -name '*.xctestrun' -o -name '*.app' -o -name '*.appex' \
        -o -path './*/PackageFrameworks/*.framework' \) -prune -print) >"$OUT/pack.txt"
    tar -czf "$PACK" -C "$PRODUCTS" -T "$OUT/pack.txt"
    echo "Wrote ${PACK#"$ROOT"/} ($(du -h "$PACK" | cut -f 1 | tr -d ' '))"
    ;;
shard)
    need_mac
    number="${2:-}"
    case "$number" in
    '' | *[!0-9]*) die "which shard? make ios-test-shard SHARD=1" ;;
    esac
    [ -f "$PLAN" ] || die "there is no plan. Run make ios-test-plan."
    # On a machine that built nothing, what the plan packed.
    if [ ! -d "$PRODUCTS" ]; then
        [ -f "$PACK" ] || die "nothing is built and nothing is packed. Run make ios-test-plan."
        mkdir -p "$PRODUCTS"
        tar -xzf "$PACK" -C "$PRODUCTS"
    fi
    find_xctestrun
    forget_shard "$number"
    python3 "$SHARDS_PY" args "$PLAN" "$number" >"$OUT/only-$number.txt"
    shots
    choose
    wait_for_room 1
    make_simulator "$number"
    say "Testing shard $number on a simulator like $MODEL_NAME"
    run_shard "$number" "$NEW"
    # Red here too if a test failed, so that the shard's own job says which.
    python3 "$SHARDS_PY" check "$OUT/report-$number.json" || die "shard $number failed."
    ;;
merge)
    merge
    ;;
durations)
    [ -s "$OUT/durations.tsv" ] || die "no whole sharded run has been timed. Run make ios-test SHARDS=2."
    cp "$OUT/durations.tsv" "$ROOT/scripts/ios/test-durations.tsv"
    echo "Wrote scripts/ios/test-durations.tsv"
    ;;
*)
    die "usage: shards.sh test|plan|shard K|merge|durations"
    ;;
esac
