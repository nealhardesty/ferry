#!/usr/bin/env bash
# make ios-notices: the licence notices of the Rust crates linked into the
# app, as a file the app shows under Settings > About > Acknowledgements
# (SPEC §14.5, §19.8).
#
# MIT, BSD, ISC, Zlib and Unicode-3.0 ask that the copyright notice and the
# licence text travel with a binary; Apache-2.0 asks for the licence;
# MPL-2.0 asks that whoever receives the binary be told where the source
# is. The core is some 250 crates, so the list is made by cargo-about from
# the same graph `make core-deny` checks, never by hand.
#
#   notices.sh          writes apple/Ferry/Resources/CoreAcknowledgements.json
#   notices.sh force    writes it even when nothing it is made from changed
#
# What it is made from: core/Cargo.lock (which crates), core/about.toml
# (which licence where a crate offers a choice, and which targets), and the
# features the app's core is built with: ferry-ffi's defaults, exactly as
# scripts/bindings/apple.sh builds it. The file is generated and ignored by
# git (apple/.gitignore).
#
# cargo-about runs with --offline: it reads the licence files of the crates
# as cargo downloaded them and asks nothing of any web service, so the same
# lock file gives the same notices on every machine. A crate that ships no
# licence file gets the standard text of its licence.
set -euo pipefail
# shellcheck source=scripts/ios/common.sh
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"

mode="${1:-}"
out="$APPLE/Ferry/Resources/CoreAcknowledgements.json"
config="$ROOT/core/about.toml"
lock="$ROOT/core/Cargo.lock"
manifest="$ROOT/core/crates/ferry-ffi/Cargo.toml"
maker="$ROOT/scripts/ios/notices.py"

[ -f "$config" ] || die "core/about.toml is missing"
[ -f "$lock" ] || die "core/Cargo.lock is missing"

# The two lists of allowed licences are one decision written twice.
python3 "$maker" accepted "$config" "$ROOT/deny.toml"

# Nothing is made again unless something it is made from is newer.
if [ "$mode" != "force" ] && [ -s "$out" ]; then
    stale=""
    for made_from in "$lock" "$config" "$manifest" "$maker" "${BASH_SOURCE[0]}" "$ROOT/scripts/toolchain.env"; do
        if [ "$made_from" -nt "$out" ]; then stale=1; fi
    done
    if [ -z "$stale" ]; then exit 0; fi
fi

have cargo || die "cargo is not installed. Run make setup."
found="$(cargo about --version 2>/dev/null || true)"
[ -n "$found" ] || die "cargo-about is not installed. Run make setup (or: cargo install --locked cargo-about --features cli --version ^$CARGO_ABOUT_VERSION)."
# Its configuration and its JSON have changed between minor versions: the
# one this was written against, or a later patch of it.
version="$(first_version "$found")"
case "$version" in
"$CARGO_ABOUT_VERSION" | "$CARGO_ABOUT_VERSION".*) ;;
*) die "cargo-about $version is installed; this needs $CARGO_ABOUT_VERSION (scripts/toolchain.env). Run make setup." ;;
esac

say "Collecting the licence notices of the core's crates (cargo-about $version)"
work="$(mktemp -d "${TMPDIR:-/tmp}/ferry-notices.XXXXXX")"
trap 'rm -rf "$work"' EXIT
# --offline needs the crates on this machine: `make setup` and any build of
# the core fetch them.
if ! (cd "$ROOT/core" && cargo about generate --format json --locked --offline --fail \
    --config "$config" --manifest-path "$manifest" --output-file "$work/about.json") 2>"$work/log"; then
    cat "$work/log" >&2
    die "cargo-about could not account for every crate. A licence that is not allowed is decided in deny.toml and core/about.toml together."
fi
python3 "$maker" write "$work/about.json" "$work/notices.json"
python3 "$maker" check "$work/notices.json" >/dev/null
mkdir -p "$(dirname "$out")"
mv "$work/notices.json" "$out"
echo "Wrote ${out#"$ROOT"/}"
