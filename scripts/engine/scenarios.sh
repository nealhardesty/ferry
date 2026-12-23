#!/usr/bin/env bash
# The long randomised sync run: generated histories with the nine promises
# (SPEC §7) checked after every run, runs cut at every store call, and the
# engine against a reference model. Called by `make test-scenarios`.
#
#   make variable   environment                  meaning
#   SEED            FERRY_SCENARIO_BASE          the first seed (default: from the clock, printed)
#   ONLY            FERRY_SCENARIO_SEED          play this one history, loudly, cut at every call
#   COUNT           FERRY_SCENARIO_COUNT         how many seeds (default 2000)
#   SECONDS         FERRY_SCENARIO_SECONDS       keep going for this long instead of a count
#   EXHAUSTIVE      FERRY_SCENARIO_EXHAUSTIVE    histories cut at every store call (default 12)
#
# The same SEED and COUNT play the same histories. A failure prints the
# seed of the history that failed and the command that replays it alone.
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
manifest="$root/core/Cargo.toml"
cargo="${CARGO:-cargo}"

if [ -n "${FERRY_SCENARIO_SEED:-}" ]; then
    echo "scenarios: replaying seed $FERRY_SCENARIO_SEED alone"
    export FERRY_SCENARIO_SEED
    exec "$cargo" test --release --no-fail-fast --manifest-path "$manifest" -p ferry-engine \
        --test scenarios --test model -- --nocapture
fi

export FERRY_SCENARIO_COUNT="${FERRY_SCENARIO_COUNT:-2000}"
export FERRY_SCENARIO_BASE="${FERRY_SCENARIO_BASE:-$(date +%s)}"
export FERRY_SCENARIO_EXHAUSTIVE="${FERRY_SCENARIO_EXHAUSTIVE:-12}"
export FERRY_SCENARIO_MAX_CALLS="${FERRY_SCENARIO_MAX_CALLS:-250}"
export FERRY_MODEL_COUNT="${FERRY_MODEL_COUNT:-$FERRY_SCENARIO_COUNT}"
if [ -n "${FERRY_SCENARIO_SECONDS:-}" ]; then
    export FERRY_SCENARIO_SECONDS
    echo "scenarios: seeds from $FERRY_SCENARIO_BASE for $FERRY_SCENARIO_SECONDS s"
else
    echo "scenarios: $FERRY_SCENARIO_COUNT seeds from $FERRY_SCENARIO_BASE"
fi
echo "scenarios: to repeat this run exactly: make test-scenarios SEED=$FERRY_SCENARIO_BASE COUNT=$FERRY_SCENARIO_COUNT"

# Both suites run to their end, so that one failure does not hide another.
"$cargo" test --release --no-fail-fast --manifest-path "$manifest" -p ferry-engine \
    --test scenarios --test model -- --nocapture
