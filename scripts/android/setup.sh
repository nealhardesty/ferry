#!/usr/bin/env bash
# make android-setup: everything the Android app needs to build, test and run.
# Safe to run again: what is there is left alone.
#
#   setup.sh          the JDK, the SDK packages, the NDK, the Rust targets,
#                     cargo-ndk, and an emulator with its system image
#   setup.sh build    the same without the emulator: what a build machine needs
#
# Installs with Homebrew (a Mac) and Google's sdkmanager only, never sudo, and
# never touches a shell profile: the make targets find these tools themselves
# (scripts/android/env.sh).
#
# Licences. sdkmanager installs nothing whose licence was not accepted. This
# accepts exactly the ones the packages below ask for, and names them:
#   android-sdk-license          the platform, build tools, platform tools,
#                                emulator and NDK
#   android-sdk-arm-dbt-license  the arm64 emulator image with Google APIs
set -euo pipefail
# shellcheck source=scripts/android/env.sh
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

mode="${1:-all}"
case "$mode" in all | build) ;; *) die "usage: setup.sh all|build" ;; esac

mac=""
if [ "$(uname -s)" = "Darwin" ]; then mac=1; fi

# ---- JDK -------------------------------------------------------------------
if [ -z "$(find_java_home)" ]; then
    if [ -n "$mac" ] && have brew; then
        say "Installing $JDK_FORMULA with Homebrew"
        brew install "$JDK_FORMULA"
    else
        die "no JDK $JDK_MIN or later was found. Install one (Temurin $JDK_MIN, or your system's package) and run this again."
    fi
fi
android_java
note "JDK $(java_version "$JAVA_HOME"): $JAVA_HOME"

# ---- SDK -------------------------------------------------------------------
sdk="$(find_android_sdk)"
if [ -z "$sdk" ]; then
    if [ -n "$mac" ]; then sdk="$HOME/Library/Android/sdk"; else sdk="$HOME/Android/Sdk"; fi
    mkdir -p "$sdk"
fi
export ANDROID_HOME="$sdk"
manager="$(find_sdkmanager "$sdk")"
if [ -z "$manager" ]; then
    if [ -n "$mac" ] && have brew; then
        say "Installing Google's command-line tools with Homebrew"
        brew install --cask android-commandlinetools
        manager="$(find_sdkmanager "$sdk")"
    fi
    [ -n "$manager" ] || die "sdkmanager was not found. Install the Android command-line tools: https://developer.android.com/studio#command-line-tools-only"
fi
note "SDK: $sdk"

# package PATH-IN-SDK, one per line; a package is there when its folder is.
packages="platform-tools
platforms;$ANDROID_PLATFORM
build-tools;$ANDROID_BUILD_TOOLS
ndk;$ANDROID_NDK_VERSION"
if [ "$mode" = "all" ]; then
    packages="$packages
emulator
$ANDROID_SYSTEM_IMAGE"
fi
missing=""
while IFS= read -r p; do
    if [ -f "$sdk/$(printf '%s' "$p" | tr ';' '/')/package.xml" ]; then
        note "$p: already installed"
    else
        missing="$missing$p
"
    fi
done <<<"$packages"

# The hashes of the two licence texts, as sdkmanager itself records an
# acceptance. A text that changes has another hash and is asked about again.
accept() { # accept NAME HASH
    mkdir -p "$sdk/licenses"
    if ! grep -qs "$2" "$sdk/licenses/$1"; then
        note "accepting the licence $1"
        printf '\n%s' "$2" >>"$sdk/licenses/$1"
    fi
}
if [ -n "$missing" ]; then
    accept android-sdk-license 24333f8a63b6825ea9c5514f83c2829b004d1fee
    if [ "$mode" = "all" ]; then accept android-sdk-arm-dbt-license 859f317696f67ef3d7f30a50a5560e7834b43903; fi
    say "Installing SDK packages (up to 4 GB to download)"
    printf '%s' "$missing" | sed 's/^/    /'
    # One at a time: sdkmanager leaves a half-made folder behind when one of
    # several fails, and the message is easier to place.
    while IFS= read -r p; do
        [ -n "$p" ] || continue
        "$manager" --sdk_root="$sdk" "$p" </dev/null | tr '\r' '\n' | grep -v '%' || true
        [ -f "$sdk/$(printf '%s' "$p" | tr ';' '/')/package.xml" ] || die "sdkmanager did not install $p."
    done <<<"$missing"
fi

# ---- Rust ------------------------------------------------------------------
channel="$(rust_channel)"
have rustup || die "rustup is not installed. Run make setup."
say "Rust targets"
# shellcheck disable=SC2086  # a deliberate word list
rustup target add --toolchain "$channel" $ANDROID_RUST_TARGETS
if cargo ndk --version >/dev/null 2>&1; then
    note "cargo-ndk: already installed"
else
    say "Building cargo-ndk with cargo"
    cargo install --locked cargo-ndk --version "^$CARGO_NDK_VERSION"
fi

"$ROOT/scripts/version.sh" sync
if [ "$mode" = "all" ]; then "$ROOT/scripts/android/emulator.sh" create; fi

echo
echo "Next: make android-build, or make android-emulator and then make android-run"
