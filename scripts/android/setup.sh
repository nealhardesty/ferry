#!/usr/bin/env bash
# make android-setup: everything the Android app needs to build, test and run.
# Safe to run again: what is there is left alone.
#
#   setup.sh          the JDK, the SDK packages, the NDK, the Rust targets,
#                     cargo-ndk, cargo-about, and an emulator with its system image
#   setup.sh build    the same without the emulator: what a build machine needs
#
# On a Mac it installs with Homebrew. On Linux it fetches Google's command-line
# tools from their own address and checks them; what only root can install it
# names, as the one apt line to run. Everything else comes through Google's
# sdkmanager, rustup and cargo. It never uses sudo and never touches a shell
# profile: the make targets find these tools themselves (scripts/android/env.sh).
#
# Licences. sdkmanager installs nothing whose licence was not accepted. This
# accepts exactly the ones the packages below ask for, and names them:
#   android-sdk-license          the platform, build tools, platform tools,
#                                emulator and NDK
#   android-sdk-arm-dbt-license  the arm64 emulator image with Google APIs, on
#                                an arm64 machine; the x86_64 image needs
#                                only the first
set -euo pipefail
# shellcheck source=scripts/android/env.sh
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

mode="${1:-all}"
case "$mode" in all | build) ;; *) die "usage: setup.sh all|build" ;; esac

mac=""
if [ "$(uname -s)" = "Darwin" ]; then mac=1; fi

# ---- What only root can install (Linux) -------------------------------------
if [ -z "$mac" ]; then
    # Google builds the NDK, aapt2 and the emulator for Linux on x86_64 only.
    [ "$(uname -m)" = "x86_64" ] || die "the Android NDK and build tools for Linux exist only for x86_64, and this is $(uname -m)."
    apt_missing=""
    if [ -z "$(find_java_home)" ]; then apt_missing="$apt_missing $JDK_APT_PACKAGE"; fi
    # A command, and the Ubuntu package that has it.
    for pair in cc:build-essential curl:curl unzip:unzip git:git python3:python3; do
        have "${pair%%:*}" || apt_missing="$apt_missing ${pair#*:}"
    done
    if [ -n "$apt_missing" ]; then
        die "some packages are missing, and installing them needs root. Run this, then make android-setup again:
    sudo apt-get update && sudo apt-get install -y$apt_missing"
    fi
fi
have rustup || die "rustup is not installed. The command is on https://rustup.rs. Open a new shell after it, then run this again."

# ---- JDK -------------------------------------------------------------------
if [ -z "$(find_java_home)" ]; then
    have brew || die "no JDK $JDK_MIN or later was found, and Homebrew is not here to install $JDK_FORMULA (https://brew.sh)."
    say "Installing $JDK_FORMULA with Homebrew"
    brew install "$JDK_FORMULA"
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
if [ -z "$manager" ] && [ -n "$mac" ]; then
    have brew || die "sdkmanager was not found, and Homebrew is not here to install it (https://brew.sh)."
    say "Installing Google's command-line tools with Homebrew"
    brew install --cask android-commandlinetools
elif [ -z "$manager" ]; then
    zip="commandlinetools-linux-${ANDROID_CMDLINE_TOOLS_BUILD}_latest.zip"
    say "Fetching Google's command-line tools (170 MB)"
    fetched="$(mktemp -d)"
    trap 'rm -rf "$fetched"' EXIT
    curl --fail --location --silent --show-error -o "$fetched/$zip" "https://dl.google.com/android/repository/$zip"
    [ "$(sha256 "$fetched/$zip")" = "$ANDROID_CMDLINE_TOOLS_SHA256" ] ||
        die "$zip is not the file that was pinned: its SHA-256 differs from ANDROID_CMDLINE_TOOLS_SHA256 in scripts/toolchain.env."
    unzip -q "$fetched/$zip" -d "$fetched"
    mkdir -p "$sdk/cmdline-tools"
    rm -rf "$sdk/cmdline-tools/latest"
    mv "$fetched/cmdline-tools" "$sdk/cmdline-tools/latest"
fi
manager="$(find_sdkmanager "$sdk")"
[ -n "$manager" ] || die "sdkmanager was not found after installing it."
note "SDK: $sdk"

# package PATH-IN-SDK, one per line; a package is there when its folder is.
packages="platform-tools
platforms;$ANDROID_PLATFORM
build-tools;$ANDROID_BUILD_TOOLS
ndk;$ANDROID_NDK_VERSION"
if [ "$mode" = "all" ]; then
    packages="$packages
emulator
$(android_system_image)"
fi
missing=""
while IFS= read -r p; do
    if [ -f "$sdk/$(sdk_path "$p")/package.xml" ]; then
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
    if [ "$mode" = "all" ] && [ "$(emulator_abi)" = "arm64-v8a" ]; then accept android-sdk-arm-dbt-license 859f317696f67ef3d7f30a50a5560e7834b43903; fi
    say "Installing SDK packages (up to 4 GB to download)"
    printf '%s' "$missing" | sed 's/^/    /'
    # One at a time: sdkmanager leaves a half-made folder behind when one of
    # several fails, and the message is easier to place.
    while IFS= read -r p; do
        [ -n "$p" ] || continue
        "$manager" --sdk_root="$sdk" "$p" </dev/null | tr '\r' '\n' | grep -v '%' || true
        [ -f "$sdk/$(sdk_path "$p")/package.xml" ] || die "sdkmanager did not install $p."
    done <<<"$missing"
fi

# ---- Rust ------------------------------------------------------------------
channel="$(rust_channel)"
say "Rust targets"
# shellcheck disable=SC2086  # a deliberate word list
rustup target add --toolchain "$channel" $ANDROID_RUST_TARGETS
if cargo ndk --version >/dev/null 2>&1; then
    note "cargo-ndk: already installed"
else
    say "Building cargo-ndk with cargo"
    cargo install --locked cargo-ndk --version "^$CARGO_NDK_VERSION"
fi
# The licence notices in the app are made by this version (scripts/android/notices.sh).
case "$(first_version "$(cargo about --version 2>/dev/null || true)")" in
"$CARGO_ABOUT_VERSION" | "$CARGO_ABOUT_VERSION".*) note "cargo-about: already installed" ;;
*)
    say "Building cargo-about with cargo"
    cargo install --locked cargo-about --version "^$CARGO_ABOUT_VERSION" --features cli
    ;;
esac

"$ROOT/scripts/version.sh" sync
if [ "$mode" = "all" ]; then "$ROOT/scripts/android/emulator.sh" create; fi

echo
echo "Next: make android-build, or make android-emulator and then make android-run"
