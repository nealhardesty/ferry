#!/usr/bin/env bash
# The Android app: build, run, test, check and package it. The make targets in
# mk/android.mk call this.
#
#   app.sh build            the debug APK (CONFIG=release: the release one, unsigned)
#   app.sh run              builds for the device's architecture, installs, launches
#   app.sh test             unit tests on this machine, against the real core
#   app.sh connected-test   tests on a device or emulator
#   app.sh walk             the first minutes with Ferry, on a fresh install in an emulator
#   app.sh lint             formatting, then Android lint
#   app.sh fmt              formats the Kotlin sources
#   app.sh release          the signed release APK, into dist/ with its checksum
#   app.sh verify [APK]     signature and 16 KB alignment of an APK
#   app.sh screenshot FILE  the device's screen as a PNG
#
#   DEVICE=<serial>   which device; needed only when several are connected
#   ONLY=<class>      connected-test: one test class, or class#method
#   UNSIGNED=1        verify: do not ask for the release signature
#
# release needs the release key (android/README.md, "The release key"). It never
# makes one, and nothing here can.
set -euo pipefail
# shellcheck source=scripts/android/env.sh
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

mode="${1:-}"
CONFIG="${CONFIG:-debug}"
app_id="$FERRY_BUNDLE_ID"
if [ "$CONFIG" = "debug" ]; then app_id="$FERRY_BUNDLE_ID.debug"; fi
outputs="$ANDROID/app/build/outputs/apk"

gradle() {
    android_java
    android_sdk
    "$ROOT/scripts/version.sh" sync >/dev/null
    (cd "$ANDROID" && ./gradlew --console=plain "$@")
}

# The one device to use, into $serial.
serial=""
choose_device() {
    local found count
    if [ -n "${DEVICE:-}" ]; then
        serial="$DEVICE"
    else
        found="$(adb devices | awk 'NR > 1 && $2 == "device" { print $1 }')"
        count="$(printf '%s\n' "$found" | grep -c . || true)"
        [ "$count" != 0 ] || die "no Android device is connected and no emulator is running. Run make android-emulator."
        [ "$count" = 1 ] || die "several devices are connected. Say which with DEVICE=: $(printf '%s' "$found" | tr '\n' ' ')"
        serial="$found"
    fi
    [ "$(adb -s "$serial" get-state 2>/dev/null || true)" = "device" ] || die "the device $serial is not answering."
}

device_abi() {
    local abi
    for abi in $(adb -s "$serial" shell getprop ro.product.cpu.abilist | tr ',\r' '  '); do
        case "$abi" in arm64-v8a | x86_64)
            printf '%s\n' "$abi"
            return 0
            ;;
        esac
    done
    die "$serial has neither arm64-v8a nor x86_64."
}

libs() { # libs [ABIS]
    CONFIG="$CONFIG" ANDROID_ABIS="${1:-}" "$ROOT/scripts/bindings/kotlin.sh" libs
}

host_library() {
    CONFIG=debug "$ROOT/scripts/bindings/kotlin.sh" bindings
    FERRY_HOST_LIBRARY_DIR="$("$ROOT/scripts/bindings/kotlin.sh" host-dir)"
    export FERRY_HOST_LIBRARY_DIR
}

verify() { # verify APK
    local apk="$1" tools dir libs_found lib
    [ -f "$apk" ] || die "there is no APK at $apk"
    android_java
    android_sdk
    tools="$ANDROID_HOME/build-tools/$ANDROID_BUILD_TOOLS"
    say "Checking $(basename "$apk")"
    "$tools/zipalign" -c -P 16 4 "$apk" || die "the native libraries inside the APK are not on 16 KB boundaries."
    dir="$(mktemp -d)"
    # shellcheck disable=SC2064  # the folder as it is now
    trap "rm -rf '$dir'" EXIT
    unzip -q "$apk" 'lib/*' -d "$dir"
    libs_found="$(find "$dir/lib" -name '*.so' | sort)"
    for abi in arm64-v8a x86_64; do
        [ -f "$dir/lib/$abi/libferry_ffi.so" ] || {
            if [ "$CONFIG" = "release" ]; then die "the APK has no core for $abi."; fi
            note "no core for $abi: a build for one device"
        }
    done
    [ ! -d "$dir/lib/armeabi-v7a" ] && [ ! -d "$dir/lib/x86" ] || die "the APK holds 32-bit libraries (SPEC §20.4)."
    while IFS= read -r lib; do
        "$ROOT/scripts/android/alignment.sh" "$lib"
        note "16 KB aligned: ${lib#"$dir"/}"
    done <<<"$libs_found"
    if [ -n "${UNSIGNED:-}" ]; then
        note "UNSIGNED: the signature was not checked"
        return 0
    fi
    local report
    report="$("$tools/apksigner" verify --verbose --print-certs "$apk")" || die "the APK is not signed, or its signature is wrong."
    grep -q 'v2 scheme.*: true' <<<"$report" || die "the APK has no v2 signature."
    grep -q 'v3 scheme.*: true' <<<"$report" || die "the APK has no v3 signature."
    if grep -q 'CN=Android Debug' <<<"$report"; then die "the APK is signed with the debug key."; fi
    grep 'SHA-256 digest' <<<"$report" | head -n 1 | sed 's/^/    /'
}

walk() { # walk STEP: one step of WalkTest, in a process of its own
    local out
    say "$1"
    adb -s "$serial" shell am force-stop "$app_id"
    # `am instrument` always succeeds, so what it prints is read.
    out="$(adb -s "$serial" shell am instrument -w -r -e walk "$name" -e class "$FERRY_BUNDLE_ID.WalkTest#$1" \
        "$app_id.test/androidx.test.runner.AndroidJUnitRunner")"
    if grep -q '^INSTRUMENTATION_STATUS_CODE: 0' <<<"$out" && grep -q '^OK (1 test)' <<<"$out"; then
        note "passed"
    else
        printf '%s\n' "$out" >&2
        return 1
    fi
}

case "$mode" in
build)
    libs "${ANDROID_ABIS:-}"
    if [ "$CONFIG" = "release" ]; then
        unset FERRY_KEYSTORE_FILE # never signed by this target
        gradle :app:assembleRelease
        note "$outputs/release/app-release-unsigned.apk"
    else
        gradle :app:assembleDebug
        note "$outputs/debug/app-debug.apk"
    fi
    ;;
run)
    android_sdk
    choose_device
    CONFIG=debug
    app_id="$FERRY_BUNDLE_ID.debug"
    libs "$(device_abi)"
    gradle :app:assembleDebug
    say "Installing on $serial"
    adb -s "$serial" install -r "$outputs/debug/app-debug.apk"
    adb -s "$serial" shell am start -W -n "$app_id/$FERRY_BUNDLE_ID.MainActivity"
    ;;
test)
    host_library
    gradle :core:testDebugUnitTest :app:testDebugUnitTest
    ;;
connected-test)
    android_sdk
    choose_device
    CONFIG=debug
    libs "$(device_abi)"
    export ANDROID_SERIAL="$serial"
    if [ -n "${ONLY:-}" ]; then
        gradle :app:connectedDebugAndroidTest "-Pandroid.testInstrumentationRunnerArguments.class=$ONLY"
    else
        gradle :app:connectedDebugAndroidTest
    fi
    ;;
walk)
    android_sdk
    choose_device
    # It removes Ferry's debug copy first, with everything it knows: never from a phone.
    # Asked of the device: an emulator on Windows is reached by an address, not a name.
    [ "$(adb -s "$serial" shell getprop ro.boot.qemu | tr -d '\r')" = 1 ] ||
        die "android-walk starts from a fresh install, so it runs only in an emulator, and $serial is not one."
    CONFIG=debug
    app_id="$FERRY_BUNDLE_ID.debug"
    libs "$(device_abi)"
    gradle :app:assembleDebug :app:assembleDebugAndroidTest
    adb -s "$serial" uninstall "$app_id" >/dev/null 2>&1 || true
    adb -s "$serial" install -r "$outputs/debug/app-debug.apk"
    adb -s "$serial" install -r "$outputs/androidTest/debug/app-debug-androidTest.apk"
    adb -s "$serial" shell rm -f /sdcard/walk-failed.png
    name="ferry-walk-$(date +%s)"
    walked=1
    walk step1_firstSync && walk step2_afterARestart || walked=0
    if [ "$walked" = 0 ]; then
        mkdir -p "$ANDROID/build"
        adb -s "$serial" pull /sdcard/walk-failed.png "$ANDROID/build/walk-failed.png" >/dev/null || true
    fi
    walk step3_cleanUp || note "$name may be left on the test server"
    [ "$walked" = 1 ] || die "the walk stopped. The screen is in android/build/walk-failed.png."
    ;;
lint)
    # Android lint reads compiled sources, so the bindings must exist.
    if [ ! -f "$ANDROID/core/src/main/java/uniffi/ferry_ffi/ferry_ffi.kt" ]; then
        "$ROOT/scripts/bindings/kotlin.sh" bindings
    fi
    gradle ktlintCheck :app:lintDebug
    ;;
fmt)
    gradle ktlintFormat
    ;;
release)
    guide="android/README.md, The release key"
    [ -n "${ANDROID_KEYSTORE_FILE:-}${ANDROID_KEYSTORE_BASE64:-}" ] ||
        die "there is no release key. Set ANDROID_KEYSTORE_FILE (or ANDROID_KEYSTORE_BASE64). How to make the key, once: $guide"
    for v in ANDROID_KEYSTORE_PASSWORD ANDROID_KEY_ALIAS ANDROID_KEY_PASSWORD; do
        [ -n "$(eval "printf '%s' \"\${$v:-}\"")" ] || die "$v is not set. See $guide"
    done
    if [ -n "${ANDROID_KEYSTORE_FILE:-}" ]; then
        [ -f "$ANDROID_KEYSTORE_FILE" ] || die "ANDROID_KEYSTORE_FILE names no file."
        FERRY_KEYSTORE_FILE="$ANDROID_KEYSTORE_FILE"
    else
        key_dir="$(mktemp -d)"
        # shellcheck disable=SC2064  # the folder as it is now
        trap "rm -rf '$key_dir'" EXIT
        (umask 077 && printf '%s' "$ANDROID_KEYSTORE_BASE64" | base64 --decode >"$key_dir/release.jks")
        FERRY_KEYSTORE_FILE="$key_dir/release.jks"
    fi
    export FERRY_KEYSTORE_FILE
    CONFIG=release
    libs
    # Without the configuration cache: it would write the passwords to disk.
    gradle --no-configuration-cache :app:assembleRelease
    version="$(ferry_version)"
    mkdir -p "$ROOT/dist"
    cp "$outputs/release/app-release.apk" "$ROOT/dist/ferry-$version.apk"
    (cd "$ROOT/dist" && printf '%s  %s\n' "$(sha256 "ferry-$version.apk")" "ferry-$version.apk" >"ferry-$version.apk.sha256")
    echo "Wrote dist/ferry-$version.apk and its checksum. Next: make android-verify"
    ;;
verify)
    apk="${2:-}"
    if [ -z "$apk" ] && [ -n "${UNSIGNED:-}" ]; then
        apk="$outputs/release/app-release-unsigned.apk"
        [ -f "$apk" ] || die "there is no $apk. Run make android-build CONFIG=release."
    elif [ -z "$apk" ]; then
        apk="$ROOT/dist/ferry-$(ferry_version).apk"
        CONFIG=release
        [ -f "$apk" ] || die "there is no $apk. Run make android-release, or name another with APK=."
    fi
    verify "$apk"
    ;;
screenshot)
    android_sdk
    choose_device
    out="${2:-}"
    [ -n "$out" ] || die "usage: app.sh screenshot FILE"
    mkdir -p "$(dirname "$out")"
    adb -s "$serial" exec-out screencap -p >"$out"
    note "$out"
    ;;
*) die "usage: app.sh build|run|test|connected-test|walk|lint|fmt|release|verify|screenshot" ;;
esac
