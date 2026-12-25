#!/usr/bin/env bash
# make setup: installs what can be installed without asking.
#
#   setup.sh core   the pinned Rust toolchain and the cargo tools the core
#                   needs. This is what CI's Linux job runs.
#   setup.sh all    the above, plus the iOS and Android Rust targets,
#                   cargo-ndk, the linters and, on a Mac, XcodeGen and
#                   librsvg for the iOS app.
#
# It never installs Xcode, a JDK, the Android SDK or Docker, and never runs
# anything with sudo: those are reported by make doctor for a person to do.
# Every step is safe to run again.
set -euo pipefail
# shellcheck source=scripts/lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

mode="${1:-all}"
case "$mode" in core | all) ;; *) die "usage: setup.sh core|all" ;; esac

cd "$ROOT"
channel="$(rust_channel)"
[ -n "$channel" ] || die "rust-toolchain.toml has no channel"

# ---- Rust ------------------------------------------------------------------
have rustup || die "rustup is not installed. Install it from https://rustup.rs and run make setup again."

say "Rust $channel with rustfmt and clippy"
rustup toolchain install "$channel" --profile minimal --component rustfmt --component clippy --no-self-update

if [ "$mode" = "all" ]; then
    targets="$ANDROID_RUST_TARGETS"
    if [ "$(uname -s)" = "Darwin" ]; then
        targets="$IOS_RUST_TARGETS $targets"
    else
        note "Not a Mac: skipping the iOS targets ($IOS_RUST_TARGETS)."
    fi
    say "Rust targets for the apps"
    # shellcheck disable=SC2086  # a deliberate word list
    rustup target add --toolchain "$channel" $targets
fi

# ---- Tools -----------------------------------------------------------------
# ensure NAME PROBE BREW_FORMULA CARGO_CRATE [CARGO_VERSION] [CARGO_FEATURES]
# Installs with Homebrew where there is a formula (a download, not a build),
# otherwise builds with cargo. An empty formula or crate means "not that way".
ensure() {
    local name="$1" probe="$2" formula="$3" crate="$4" version="${5:-}" features="${6:-}"
    if eval "$probe" >/dev/null 2>&1; then
        note "$name: already installed"
        return 0
    fi
    if [ -n "$formula" ] && have brew; then
        say "Installing $name with Homebrew"
        brew install "$formula"
    elif [ -n "$crate" ]; then
        say "Building $name with cargo (this takes a few minutes)"
        # A crate whose program sits behind a feature installs nothing
        # without it, and cargo still exits 0 (cargo-about, 2026-12-25): so
        # the probe is asked again afterwards.
        set -- cargo install --locked "$crate"
        if [ -n "$version" ]; then set -- "$@" --version "^$version"; fi
        if [ -n "$features" ]; then set -- "$@" --features "$features"; fi
        "$@"
        if ! eval "$probe" >/dev/null 2>&1; then
            die "$name was built but is still not there: cargo installed no program for it."
        fi
    else
        warn "$name is not installed and there is no unattended way to install it here."
        return 0
    fi
}

say "Cargo tools"
ensure cargo-deny "cargo deny --version" cargo-deny cargo-deny
ensure cargo-audit "cargo audit --version" cargo-audit cargo-audit
ensure git-cliff "git-cliff --version" git-cliff git-cliff
# The crates' licence notices in the apps (make ios-notices). Built with
# cargo so that the version is the pinned one; Homebrew's would be whatever
# is newest.
ensure cargo-about "cargo about --version | grep -q ' $CARGO_ABOUT_VERSION\\.'" "" cargo-about "$CARGO_ABOUT_VERSION" cli

if [ "$mode" = "all" ]; then
    ensure cargo-ndk "cargo ndk --version" "" cargo-ndk "$CARGO_NDK_VERSION"
    say "Linters"
    ensure shellcheck "shellcheck --version" shellcheck ""
    ensure actionlint "actionlint -version" actionlint ""
    if [ "$(uname -s)" = "Darwin" ]; then
        say "Tools for the iOS app"
        # XcodeGen writes the Xcode project; librsvg renders the app icon.
        ensure xcodegen "xcodegen --version" xcodegen ""
        ensure rsvg-convert "rsvg-convert --version" librsvg ""
    fi
fi

# ---- Generated files -------------------------------------------------------
say "Generated version files"
"$ROOT/scripts/version.sh" sync

say "Fetching the core's dependencies"
cargo fetch --manifest-path "$ROOT/core/Cargo.toml" --locked

echo
if [ "$mode" = "all" ]; then
    STRICT="" "$ROOT/scripts/doctor.sh" || true
    echo
    echo "Next: make check"
    echo "Optional: make hooks, to check commit messages before they are made."
fi
