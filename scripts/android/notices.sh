#!/usr/bin/env bash
# The licence notices the Android app shows under Settings > Acknowledgements
# (SPEC §20.4), into android/build/notices/assets/notices, which Gradle packs:
#
#   core.json        the core's Rust crates, as built for Android
#   libraries.json   the Kotlin and Java libraries in the release build
#
#   notices.sh          makes what is missing or older than what it is made from
#   notices.sh force    makes both
#
# Both are generated from what the build really links, never by hand, and are
# not in git. The first uses the iPhone app's own generator and configuration
# (scripts/ios/notices.py, core/about.toml) with Android's targets: the two
# apps link different crates.
set -euo pipefail
# shellcheck source=scripts/android/env.sh
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

mode="${1:-}"
out="$ANDROID/build/notices/assets/notices"
here="$ROOT/scripts/android"
maker="$ROOT/scripts/ios/notices.py"
config="$ROOT/core/about.toml"
copying="$ROOT/apple/Ferry/Resources/Acknowledgements-libgit2.txt"

stale() { # stale OUT MADE_FROM...
    local made="$1" from
    shift
    if [ "$mode" = "force" ] || [ ! -s "$made" ]; then return 0; fi
    for from in "$@"; do
        if [ "$from" -nt "$made" ]; then return 0; fi
    done
    return 1
}

mkdir -p "$out"
work="$(mktemp -d "${TMPDIR:-/tmp}/ferry-notices.XXXXXX")"
trap 'rm -rf "$work"' EXIT

if stale "$out/core.json" "$ROOT/core/Cargo.lock" "$config" "$ROOT/core/crates/ferry-ffi/Cargo.toml" "$maker" \
    "$ROOT/scripts/toolchain.env" "$here/notices.sh" "$here/notices.py" "$copying"; then
    python3 "$maker" accepted "$config" "$ROOT/deny.toml"
    version="$(first_version "$(cargo about --version 2>/dev/null || true)")"
    case "$version" in
    "$CARGO_ABOUT_VERSION" | "$CARGO_ABOUT_VERSION".*) ;;
    *) die "cargo-about $CARGO_ABOUT_VERSION is needed for the licence notices (found: ${version:-none}). Run make android-setup." ;;
    esac
    say "Collecting the licence notices of the core's crates (cargo-about $version)"
    targets=""
    for target in $ANDROID_RUST_TARGETS; do targets="$targets --target $target"; done
    # Only what is not on this machine yet; the notices themselves are made offline.
    (cd "$ROOT/core" && cargo fetch --locked --quiet)
    # shellcheck disable=SC2086  # a deliberate word list
    if ! (cd "$ROOT/core" && cargo about generate --format json --locked --offline --fail $targets \
        --config "$config" --manifest-path crates/ferry-ffi/Cargo.toml --output-file "$work/about.json") 2>"$work/log"; then
        cat "$work/log" >&2
        die "cargo-about could not account for every crate. A licence that is not allowed is decided in deny.toml and core/about.toml together."
    fi
    python3 "$maker" write "$work/about.json" "$work/core.json" | sed 's/^/    /'
    # The iPhone app's copy: a unit test there fails when libgit2 moves on without it.
    python3 "$here/notices.py" libgit2 "$copying" "$ROOT/core/Cargo.lock" "$work/core.json"
    mv "$work/core.json" "$out/core.json"
fi

if stale "$out/libraries.json" "$ANDROID/gradle/libs.versions.toml" "$ANDROID/app/build.gradle.kts" \
    "$ANDROID/core/build.gradle.kts" "$here/notices.py" "$here/notices.sh" "$here"/licences/*; then
    android_java
    android_sdk
    "$ROOT/scripts/version.sh" sync >/dev/null
    say "Collecting the licence notices of the Kotlin and Java libraries"
    (cd "$ANDROID" && ./gradlew --console=plain --quiet :app:libraryList)
    python3 "$here/notices.py" write "$ANDROID/app/build/notices/libraries.tsv" "$here/licences" "$work/libraries.json" |
        sed 's/^/    /'
    mv "$work/libraries.json" "$out/libraries.json"
fi
