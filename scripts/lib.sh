#!/usr/bin/env bash
# Shared helpers for the scripts the Makefile calls. Source it; do not run it.
# Written for bash 3.2, the version macOS ships: no associative arrays, no
# mapfile, no ${var,,}.

# The repository root, wherever the caller was started from.
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export ROOT

# Pinned tool versions: the one place they are written (ARCHITECTURE §11).
# shellcheck source=scripts/toolchain.env
. "$ROOT/scripts/toolchain.env"

if [ -t 1 ]; then
    BOLD=$'\033[1m' RED=$'\033[31m' GREEN=$'\033[32m' YELLOW=$'\033[33m' DIM=$'\033[2m' RESET=$'\033[0m'
else
    BOLD="" RED="" GREEN="" YELLOW="" DIM="" RESET=""
fi
export BOLD RED GREEN YELLOW DIM RESET

say() { printf '%s==> %s%s\n' "$BOLD" "$*" "$RESET"; }
note() { printf '    %s\n' "$*"; }
warn() { printf '%swarning:%s %s\n' "$YELLOW" "$RESET" "$*" >&2; }
die() {
    printf '%sferry:%s %s\n' "$RED" "$RESET" "$*" >&2
    exit 1
}

have() { command -v "$1" >/dev/null 2>&1; }

# ver_ge A B: true when version A is at least version B. Compares dotted
# numbers field by field and ignores anything that is not a digit or a dot.
ver_ge() {
    awk -v a="$1" -v b="$2" 'BEGIN {
        gsub(/[^0-9.]/, "", a); gsub(/[^0-9.]/, "", b)
        na = split(a, x, "."); nb = split(b, y, ".")
        n = na > nb ? na : nb
        for (i = 1; i <= n; i++) {
            p = (i <= na ? x[i] : 0) + 0; q = (i <= nb ? y[i] : 0) + 0
            if (p > q) exit 0
            if (p < q) exit 1
        }
        exit 0
    }'
}

# The first dotted number in a string: "cargo-deny 0.18.3" gives "0.18.3".
first_version() {
    printf '%s\n' "$1" | sed -n 's/[^0-9]*\([0-9][0-9]*\(\.[0-9][0-9]*\)*\).*/\1/p' | head -n 1
}

# The Rust channel pinned in rust-toolchain.toml.
rust_channel() {
    sed -n 's/^channel *= *"\(.*\)"/\1/p' "$ROOT/rust-toolchain.toml"
}

# The version written in VERSION.
ferry_version() {
    tr -d ' \n' <"$ROOT/VERSION"
}
