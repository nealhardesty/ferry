#!/usr/bin/env bash
# The planner benchmarks (SPEC §23), each measure in its own process so
# that its peak memory can be read. Called by `make core-bench`.
#
#   FERRY_BENCH_FILES   how many files a side (default 100000)
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
manifest="$root/core/Cargo.toml"
cargo="${CARGO:-cargo}"

# Build, and learn where the test binary is.
built="$("$cargo" test --release --manifest-path "$manifest" -p ferry-engine --test bench --no-run 2>&1)" || {
    echo "$built" >&2
    exit 1
}
bin="$(echo "$built" | sed -n 's/^ *Executable tests\/bench\.rs (\(.*\))$/\1/p' | tail -1)"
case "$bin" in
    /*) ;;
    *) bin="$PWD/$bin" ;; # cargo names it from where it was called
esac
if [ ! -x "$bin" ]; then
    echo "bench: could not find the benchmark binary in cargo's output" >&2
    echo "$built" >&2
    exit 1
fi

status=0
for name in planner_alone_no_changes engine_plans_and_runs_no_changes; do
    log="$(mktemp -t ferry-bench.XXXXXX)"
    if [ "$(uname)" = "Darwin" ]; then
        /usr/bin/time -l "$bin" --ignored --exact "$name" --nocapture >"$log" 2>&1 || status=1
        peak="$(awk '/maximum resident set size/ {printf "%.0f", $1 / 1048576}' "$log")"
    elif /usr/bin/time -v true >/dev/null 2>&1; then
        /usr/bin/time -v "$bin" --ignored --exact "$name" --nocapture >"$log" 2>&1 || status=1
        peak="$(awk -F: '/Maximum resident set size/ {printf "%.0f", $2 / 1024}' "$log")"
    else
        "$bin" --ignored --exact "$name" --nocapture >"$log" 2>&1 || status=1
        peak=""
    fi
    grep '^bench:' "$log" || true
    grep -E 'panicked|assertion' "$log" || true
    if [ -n "$peak" ]; then
        echo "bench: $name: peak memory of the whole process ${peak} MB (target for a sync run: under 150 MB)"
    else
        echo "bench: $name: peak memory not measured (no /usr/bin/time that reports it)"
    fi
    rm -f "$log"
done
exit $status
