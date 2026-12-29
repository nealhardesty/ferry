#!/usr/bin/env bash
# The git core's own tests, in an emulator, on Android's shared storage, where
# other apps save files too: it can neither exchange two files nor make a
# link, so what is proven on a computer is not proven there (SPEC §20.5).
#
#   git-storage.sh [PART...]    all parts, or these:
#     unit       every unit test, on the shared storage
#     race       4,000 files saved by another program during switches
#     kills      400 rounds in which Ferry's process is ended meanwhile
#     pairs      ended at every point, and at every point of the recovery
#     remote     clone, fetch, pull and push
#     scenario   whole stories, with processes that are ended
#   PRIVATE=1        the same in the app storage's file system, to compare
#   ROUNDS=<n>       for race and kills
#   DEVICE=<serial>  which emulator; needed only when several run
#
# The tests compare Ferry with git itself, which Android does not have, so
# git is built for the device once. Known failures on the shared storage: the
# three tests that make symbolic links, and the one that expects a lock
# (a_discard_copes_with_folders_and_links, a_switch_moves_files_folders_links_and_modes,
# a_switch_never_loses_a_change, a_repository_somebody_else_holds_is_left_alone).
# Anything else that fails is a finding.
set -euo pipefail
# shellcheck source=scripts/android/env.sh
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

GIT_VERSION=2.98.0
GIT_SHA256=e47d8a27b093a7f1c3bb7dd0b11af9a9f187b14b62349033f45e7e3c7ad15725

android_sdk
android_ndk
serial="${DEVICE:-$(adb devices | awk 'NR > 1 && $2 == "device" { print $1 }')}"
[ "$(printf '%s\n' "$serial" | grep -c .)" = 1 ] || die "start one emulator (make android-emulator), or say which with DEVICE=."
on() { adb -s "$serial" shell "$@"; }
[ "$(on getprop ro.boot.qemu | tr -d '\r')" = 1 ] || die "$serial is not an emulator."

abi="$(on getprop ro.product.cpu.abi | tr -d '\r')"
case "$abi" in
arm64-v8a) triple=aarch64-linux-android ;;
x86_64) triple=x86_64-linux-android ;;
*) die "$serial is $abi, which Ferry is not built for." ;;
esac
bin="$(printf '%s\n' "$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*/bin | head -n 1)"
target="${CARGO_TARGET_DIR:-$ROOT/core/target}"
work="$target/android-git/$abi"
mkdir -p "$work"

if [ ! -x "$work/git" ]; then
    say "Building git $GIT_VERSION for the emulator, once"
    archive="$work/git-$GIT_VERSION.tar.xz"
    [ -f "$archive" ] || curl --fail --location --silent --show-error -o "$archive" \
        "https://mirrors.edge.kernel.org/pub/software/scm/git/git-$GIT_VERSION.tar.xz"
    [ "$(sha256 "$archive")" = "$GIT_SHA256" ] || die "$archive is not the file it should be. Delete it and try again."
    tar -xf "$archive" -C "$work"
    # Android's C library cannot cancel threads, and git only turns that off.
    cat >"$work/bionic.h" <<'EOF'
#include <pthread.h>
#define PTHREAD_CANCEL_DISABLE 0
#define pthread_setcancelstate(a, b) ((void)(b), 0)
EOF
    # Files on the shared storage belong to another user than whoever made
    # them, which git takes for an attack. This git only serves these tests.
    awk '{ print } /^static int ensure_valid_ownership/ { inside = 1 }
        inside && /^{/ { print "\tif (1) return 1;"; inside = 0; done = 1 }
        END { exit !done }' "$work/git-$GIT_VERSION/setup.c" >"$work/setup.c" || die "git's setup.c is not as expected."
    cp "$work/setup.c" "$work/git-$GIT_VERSION/setup.c"
    make -C "$work/git-$GIT_VERSION" -j"${CARGO_JOBS:-4}" uname_S=Linux \
        CC="$bin/${triple}31-clang" AR="$bin/llvm-ar" CFLAGS="-O2 -include $work/bionic.h" \
        NO_OPENSSL=1 NO_CURL=1 NO_EXPAT=1 NO_GETTEXT=1 NO_TCLTK=1 NO_PERL=1 NO_PYTHON=1 NO_ICONV=1 \
        NO_REGEX=NeedsStartEnd NO_RUST=1 NO_NSEC= HAVE_SYNC_FILE_RANGE= CSPRNG_METHOD= HAVE_GETDELIM=1 \
        PTHREAD_LIBS= git git-http-backend >"$work/git.log" 2>&1 || {
        tail -n 20 "$work/git.log" >&2
        die "git did not build. All of it: $work/git.log"
    }
    cp "$work/git-$GIT_VERSION/git-http-backend" "$work/git-$GIT_VERSION/git" "$work/"
fi

say "Building the tests for $abi"
# cargo-ndk keeps cargo's list of what it made to itself, so it only says how.
(
    cd "$ROOT/core"
    how="$(cargo ndk-env --target "$abi" --platform 31)"
    eval "$how"
    # Its own linker only works for cargo-ndk itself.
    linker="CARGO_TARGET_$(printf '%s' "$triple" | tr 'a-z-' 'A-Z_')_LINKER"
    export "$linker=$bin/${triple}31-clang"
    cargo test --target "$triple" --locked --no-run -p ferry-git --release \
        --message-format=json-render-diagnostics ${CARGO_JOBS:+-j "$CARGO_JOBS"}
) >"$work/tests.json"
there=/data/local/tmp/ferry-git-tests
on "mkdir -p $there/bin $there/none $there/tmp"
for name in ferry_git remote scenario; do
    # What this very build made, never an older one that lies beside it.
    built="$(python3 -c '
import json, sys
for line in open(sys.argv[1]):
    made = json.loads(line) if line.startswith("{") else {}
    if made.get("executable") and made["target"]["name"] == sys.argv[2] and made["profile"]["test"]:
        print(made["executable"])
' "$work/tests.json" "$name" | tail -n 1)"
    [ -n "$built" ] || die "the build made no test program $name."
    adb -s "$serial" push "$built" "$there/$name" >/dev/null
done
adb -s "$serial" push "$work/git" "$work/git-http-backend" "$there/bin/" >/dev/null
on "cd $there/bin && for name in git-receive-pack git-upload-pack git-upload-archive; do ln -sf git \$name; done
    chmod 755 $there/bin/* $there/ferry_git $there/remote $there/scenario"

place=/sdcard/FerryGitTest
if [ -n "${PRIVATE:-}" ]; then place="$there/tmp"; fi
failed=""
run() { # run PART PROGRAM ARGS...   its environment in $settings
    local part="$1" code=0
    shift
    say "$part, in $place, from $(date +%H:%M)"
    on "mkdir -p $place && cd $there && export PATH=$there/bin:\$PATH GIT_EXEC_PATH=$there/bin GIT_TEMPLATE_DIR=$there/none \
        TMPDIR=$place HOME=$there $settings; \
        ./$*" >"$work/$part.log" 2>&1 || code=$?
    grep -E 'panicked|^test .*FAILED|^test result|rounds|lost' "$work/$part.log" || true
    [ "$code" = 0 ] || failed="$failed $part"
}
[ $# -gt 0 ] || set -- unit race kills pairs remote scenario
for part in "$@"; do
    settings=""
    case "$part" in
    unit) run unit ferry_git --test-threads=2 ;;
    race)
        settings="FERRY_GIT_ROUNDS=${ROUNDS:-4000}"
        run race ferry_git a_save_at_any --nocapture
        ;;
    kills)
        settings="FERRY_GIT_ROUNDS=${ROUNDS:-400}"
        run kills ferry_git again_and_again --nocapture
        ;;
    pairs)
        settings="FERRY_GIT_ALL=1"
        run pairs ferry_git ending_twice --nocapture
        ;;
    remote) run remote remote --test-threads=2 ;;
    scenario) run scenario scenario --nocapture ;;
    *) die "there is no part $part. The parts: unit race kills pairs remote scenario" ;;
    esac
done
on "rm -rf /sdcard/FerryGitTest $there/tmp"
[ -z "$failed" ] || die "failed:$failed. The logs: $work. Four unit tests are known to fail on the shared storage (see the top of $0)."
