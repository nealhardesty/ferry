#!/usr/bin/env bash
# Names beyond ASCII on Android's x86_64: Ferry brings its own strcasecmp
# there (ARCHITECTURE §7.9), and a linker that takes the C library's instead
# says nothing about it.
#
#   names.sh          builds ferry-git's tests for x86_64 Android and runs the
#                     faulty case in an x86_64 container. Needs the NDK, cargo-ndk
#                     and Docker.
#   names.sh so FILE...   whether a built libferry_ffi.so for x86_64 has it
#                     inside: neither asked of the C library nor offered to
#                     others. Needs the NDK only.
set -euo pipefail
# shellcheck source=scripts/android/env.sh
. "$(dirname "${BASH_SOURCE[0]}")/../android/env.sh"

android_ndk
bin="$(printf '%s\n' "$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*/bin | head -n 1)"

if [ "${1:-}" = so ]; then
    shift
    [ $# -gt 0 ] || die "which file? names.sh so <libferry_ffi.so>"
    for lib in "$@"; do
        [ -f "$lib" ] || die "there is no $lib."
        "$bin/llvm-readelf" -h "$lib" | grep 'X86-64' >/dev/null || die "$lib is not for x86_64."
        LC_ALL=C grep -a 'core\.precomposeunicode' "$lib" >/dev/null || die "$lib has no libgit2 in it, so this says nothing."
        # What a library asks of others and what it offers them is in one table.
        seen="$("$bin/llvm-nm" -D "$lib" | grep -E ' strn?casecmp(@.*)?$' || true)"
        [ -z "$seen" ] || die "$lib compares names with another strcasecmp than Ferry's: $seen"
        say "$lib compares names itself"
    done
    exit 0
fi

have docker || die "this needs Docker, for an x86_64 machine."
triple=x86_64-linux-android
work="${CARGO_TARGET_DIR:-$ROOT/core/target}/names"
mkdir -p "$work"
say "Building ferry-git's tests for x86_64 Android"
(
    cd "$ROOT/core"
    how="$(cargo ndk-env --target x86_64 --platform "$ANDROID_MIN_SDK")"
    eval "$how"
    export CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER="$bin/${triple}${ANDROID_MIN_SDK}-clang"
    # Static, for a container has no Android in it. The C library then holds
    # a second copy of what Rust and the compiler bring; the first counts.
    helpers="$(find "$ANDROID_NDK_HOME" -name libclang_rt.builtins-x86_64-android.a | head -n 1)"
    export CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS="-C target-feature=+crt-static -C relocation-model=static -C link-arg=-Wl,-z,muldefs -C link-arg=$helpers"
    CARGO_TARGET_DIR="$work" cargo test --target "$triple" --locked --no-run -p ferry-git --lib \
        --message-format=json-render-diagnostics ${CARGO_JOBS:+-j "$CARGO_JOBS"}
) >"$work/tests.json"
built="$(python3 -c '
import json, sys
for line in open(sys.argv[1]):
    made = json.loads(line) if line.startswith("{") else {}
    if made.get("executable") and made["profile"]["test"]:
        print(made["executable"])
' "$work/tests.json" | tail -n 1)"
[ -n "$built" ] || die "the build made no test program."
cp "$built" "$work/ferry_git"

say "Running the faulty case in an x86_64 container"
# shellcheck disable=SC2016
docker run --rm --platform linux/amd64 -v "$work:/w:ro" alpine:3.22 sh -ec '
    apk add -q git
    export TMPDIR=/tmp HOME=/tmp
    /w/ferry_git a_name_beyond_ascii ferry_stages_what 2>&1 | tee /tmp/log
    grep -q "test result: ok. 2 passed" /tmp/log'
