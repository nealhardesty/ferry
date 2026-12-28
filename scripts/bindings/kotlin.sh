#!/usr/bin/env bash
# make bindings-kotlin, make android-libs: the core as the Android app links it.
#
#   kotlin.sh bindings   builds the core for this machine, and generates the
#                        Kotlin source from it. Needs no Android toolchain.
#                        The library stays where cargo put it: the unit tests
#                        load it and so run against the real core.
#   kotlin.sh libs       builds the core for each Android architecture into
#                        android/app/src/main/jniLibs, checks its page
#                        alignment, and generates the Kotlin source from it.
#   kotlin.sh host-dir   prints the folder that holds this machine's library
#
# Options, from the environment (the Makefile passes them):
#   CONFIG=debug|release      which Cargo profile to build
#   ANDROID_ABIS="arm64-v8a"  the architectures (default: both). `make
#                             android-run` asks only for the device's own.
#   CARGO_JOBS=<n>            how many jobs cargo runs at once
#   FERRY_BUILD, FERRY_COMMIT compiled into the library (SPEC §24)
#
# Everything written is generated and ignored by git. Nothing is rewritten
# when nothing changed, so Gradle does not rebuild for no reason.
set -euo pipefail
# shellcheck source=scripts/android/env.sh
. "$(dirname "${BASH_SOURCE[0]}")/../android/env.sh"

mode="${1:-libs}"
case "$mode" in bindings | libs | host-dir) ;; *) die "usage: kotlin.sh bindings|libs|host-dir" ;; esac

CONFIG="${CONFIG:-debug}"
case "$CONFIG" in
debug) profile_flag="" ;;
release) profile_flag="--release" ;;
*) die "CONFIG must be debug or release, not '$CONFIG'" ;;
esac

core="$ROOT/core"
# Where cargo puts what it builds (see apple.sh for why this is read).
target_dir="${CARGO_TARGET_DIR:-$core/target}"
case "$target_dir" in /*) ;; *) target_dir="$PWD/$target_dir" ;; esac
export CARGO_TARGET_DIR="$target_dir"
if [ "$mode" = "host-dir" ]; then
    printf '%s\n' "$target_dir/debug"
    exit 0
fi

have cargo || die "cargo is not installed. Run make setup."
if [ -n "${CARGO_JOBS:-}" ]; then export CARGO_BUILD_JOBS="$CARGO_JOBS"; fi
manifest="--manifest-path $core/Cargo.toml"
kotlin="$ANDROID/core/src/main/java/uniffi/ferry_ffi/ferry_ffi.kt"
jni="$ANDROID/app/src/main/jniLibs"
lib=libferry_ffi.so
host_lib=libferry_ffi.so
if [ "$(uname -s)" = "Darwin" ]; then host_lib=libferry_ffi.dylib; fi

install_if_changed() {
    if [ -f "$2" ] && cmp -s "$1" "$2"; then return 0; fi
    mkdir -p "$(dirname "$2")"
    cp "$1" "$2"
}

rust_target() {
    case "$1" in
    arm64-v8a) echo aarch64-linux-android ;;
    x86_64) echo x86_64-linux-android ;;
    *) die "ANDROID_ABIS holds '$1'. Ferry is built for arm64-v8a and x86_64 (SPEC §20.4)." ;;
    esac
}

# ---- 1. The library ---------------------------------------------------------
# `cargo rustc --crate-type cdylib` builds the shared library without
# ferry-ffi declaring one, as apple.sh does for its static library.
if [ "$mode" = "bindings" ]; then
    say "Building the core for this machine, to read its interface and for the unit tests"
    # shellcheck disable=SC2086  # deliberate word lists
    cargo rustc $manifest -p ferry-ffi --lib --crate-type cdylib --locked
    source_lib="$target_dir/debug/$host_lib"
else
    android_ndk
    abis="${ANDROID_ABIS:-arm64-v8a x86_64}"
    installed="$(rustup target list --installed --toolchain "$(rust_channel)" 2>/dev/null || true)"
    if [ "$CONFIG" = "release" ]; then
        # As for the iPhone: the hot paths are I/O, and size matters more.
        export CARGO_PROFILE_RELEASE_OPT_LEVEL="${FERRY_ANDROID_OPT_LEVEL:-s}"
        export CARGO_PROFILE_RELEASE_LTO="fat"
    fi
    source_lib=""
    for abi in $abis; do
        t="$(rust_target "$abi")"
        grep -qx "$t" <<<"$installed" || die "the Rust target $t is not installed. Run make android-setup."
        say "Building the core for $abi ($CONFIG)"
        # shellcheck disable=SC2086  # deliberate word lists
        (cd "$core" && cargo ndk --target "$abi" --platform "$ANDROID_MIN_SDK" \
            rustc -p ferry-ffi --lib --crate-type cdylib --locked $profile_flag)
        built="$target_dir/$t/$CONFIG/$lib"
        [ -f "$built" ] || die "the library was not built: $built"
        "$ROOT/scripts/android/alignment.sh" "$built"
        [ -n "$source_lib" ] || source_lib="$built"
        install_if_changed "$built" "$jni/$abi/$lib"
        note "$abi: $(($(wc -c <"$built") / 1024 / 1024)) MB before Gradle strips it"
    done
    # A library left from another build must not be packaged beside these.
    for dir in "$jni"/*; do
        [ -d "$dir" ] || continue
        case " $abis " in *" $(basename "$dir") "*) ;; *) rm -rf "$dir" ;; esac
    done
fi

# ---- 2. The bindings --------------------------------------------------------
say "Generating the Kotlin bindings (UniFFI $UNIFFI_VERSION)"
# shellcheck disable=SC2086  # $manifest is two words on purpose
cargo build $manifest -p ferry-ffi --features bindgen --bin uniffi-bindgen --locked
gen="$target_dir/ferry-android/gen"
rm -rf "$gen"
mkdir -p "$gen"
(cd "$core" && "$target_dir/debug/uniffi-bindgen" generate --language kotlin --no-format \
    --config "$ANDROID/core/uniffi.toml" --out-dir "$gen" "$source_lib")
[ -f "$gen/uniffi/ferry_ffi/ferry_ffi.kt" ] || die "the generator did not write uniffi/ferry_ffi/ferry_ffi.kt"
install_if_changed "$gen/uniffi/ferry_ffi/ferry_ffi.kt" "$kotlin"
echo "The Kotlin bindings are in android/core/src/main/java/uniffi/"
