#!/usr/bin/env bash
# The planner benchmarks (SPEC §23), each measure in its own process so
# that its peak memory can be read. Called by `make core-bench`.
#
# Two of the measures keep their stores and database in memory, so the
# peak of their process counts the "files" too and says nothing about the
# engine. The third, engine_memory_on_disk, is the one that answers §23's
# memory target: a database in a file, two real folders, and an allocator
# that counts what the engine holds.
#
#   FERRY_BENCH_FILES    how many files a side (default 100000)
#   FERRY_BENCH_ROUNDS   how many times planning is repeated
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
for name in planner_alone_no_changes engine_plans_and_runs_no_changes engine_memory_on_disk; do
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
    if [ -n "$peak" ] && [ "$name" = engine_memory_on_disk ]; then
        echo "bench: $name: peak resident memory of the whole process ${peak} MB (pages the system had not taken back included; the allocated figure above is what the engine held)"
    elif [ -n "$peak" ]; then
        echo "bench: $name: peak resident memory of the whole process ${peak} MB (its in-memory stores and database included: not the engine's own)"
    else
        echo "bench: $name: peak memory not measured (no /usr/bin/time that reports it)"
    fi
    rm -f "$log"
done
exit $status
