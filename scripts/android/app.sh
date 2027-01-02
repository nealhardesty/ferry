#!/usr/bin/env bash
# The Android app: build, run, test, check and package it. The make targets in
# mk/android.mk call this.
#
#   app.sh build            the debug APK (CONFIG=release: the release one, unsigned)
#   app.sh run              builds for the device's architecture, installs, launches
#   app.sh test             unit tests on this machine, against the real core
#   app.sh connected-test   tests on a device or emulator
#   app.sh walk [APK]       the first minutes with Ferry, on a fresh install in an emulator
#   app.sh panes-walk [APK] two panes, on a phone's screen and a tablet's; needs no server
#   app.sh pdf-walk [APK]   the PDF reader; needs no server
#   app.sh pdf-words-walk [APK] its words: search, selecting, as text, aloud; needs no server
#   app.sh pdf-pages-walk [APK] pages taken out of a PDF: saved, printed, copied; needs no server
#   app.sh help-walk [APK]  every page of Help, its search and links; needs no server
#   app.sh files-walk [APK] everyday work with files; needs no server
#   app.sh editor-walk [APK] the text editor; its step "server" needs `make stores-up`
#   app.sh files-more-walk [APK] names, paste, search, sharing in, transfers; needs no server
#   app.sh files-far-walk [APK] transfers over a network, other apps, vaults, films; needs `make stores-up`
#   app.sh views-walk [APK] the Tree view, slideshows, links and automation; needs no server
#   app.sh syncs-walk [APK] one tap, previews and runs; the last step needs `make stores-up`
#   app.sh syncs-more-walk [APK] the preview, Don't Sync This, Unlock and Sync, vaults, moved folders; needs no server
#   app.sh settings-walk [APK] every screen of Settings; needs no server
#   app.sh places-walk [APK] servers, certificates and SD cards; needs `make stores-up`
#   app.sh lock-walk [APK]  App Lock and a PIN; it sets a screen lock and clears it; needs no server
#   app.sh drive-walk [APK] Google Drive in an emulator, against a stand-in for Google
#   app.sh lint             formatting, then Android lint
#   app.sh fmt              formats the Kotlin sources
#   app.sh release          the signed release APK, into dist/ with its checksum
#   app.sh verify [APK]     signature and 16 KB alignment of an APK
#   app.sh screenshot FILE  the device's screen as a PNG
#
#   DEVICE=<serial>   which device; needed only when several are connected
#   ONLY=<class>      connected-test: one test class, or class#method
#   FORM=unfolded     drive-walk: with the sidebar; without it, as wide as a phone
#   UNSIGNED=1        verify: do not ask for the release signature
#
# release needs the release key: ~/.config/ferry (FERRY_KEY_DIR for another
# folder), or the ANDROID_KEYSTORE_ variables, for CI. It never makes one.
set -euo pipefail
# shellcheck source=scripts/android/env.sh
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

mode="${1:-}"
CONFIG="${CONFIG:-debug}"
app_id="$FERRY_BUNDLE_ID"
if [ "$CONFIG" = "debug" ]; then app_id="$FERRY_BUNDLE_ID.debug"; fi
outputs="$ANDROID/app/build/outputs/apk"
guide="android/README.md, The release key"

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

notices() { "$ROOT/scripts/android/notices.sh"; }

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
    python3 "$ROOT/scripts/android/notices.py" check "$apk" | sed 's/^/    /'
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
    if [ -d "$dir/lib/armeabi-v7a" ] || [ -d "$dir/lib/x86" ]; then
        die "the APK holds 32-bit libraries (SPEC §20.4)."
    fi
    while IFS= read -r lib; do
        "$ROOT/scripts/android/alignment.sh" "$lib"
        note "16 KB aligned: ${lib#"$dir"/}"
        # The stand-in for Google that tests sign in to is in debug builds of the core only (SPEC §8.5).
        if [ "$(basename "$lib")" = libferry_ffi.so ] && grep -q 'drive-stand-in' "$lib"; then
            [ "$CONFIG" != "release" ] || die "this core can be pointed away from Google: it is a debug build."
            note "a debug core: it can be pointed at a stand-in for Google"
        fi
    done <<<"$libs_found"
    # A linker that takes Android's own strcasecmp says nothing, and git then misreads names (ARCHITECTURE §7.9).
    if [ -f "$dir/lib/x86_64/libferry_ffi.so" ]; then
        "$ROOT/scripts/git/names.sh" so "$dir/lib/x86_64/libferry_ffi.so" >/dev/null || exit 1
        note "x86_64 compares names beyond ASCII itself"
    fi
    if [ -n "${UNSIGNED:-}" ]; then
        note "UNSIGNED: the signature was not checked"
        return 0
    fi
    local report
    # As the phones Ferry is for see it, then as an older one would: apksigner
    # reads a v2 signature only when Android before 9 is asked for.
    "$tools/apksigner" verify "$apk" || die "the APK is not signed, or its signature is wrong."
    report="$("$tools/apksigner" verify --min-sdk-version 24 --verbose --print-certs "$apk")" || die "the APK is not signed, or its signature is wrong."
    if grep -q 'CN=Android Debug' <<<"$report"; then die "the APK is signed with the debug key."; fi
    grep -q 'v2 scheme.*: true' <<<"$report" || die "the APK has no v2 signature."
    grep -q 'v3 scheme.*: true' <<<"$report" || die "the APK has no v3 signature."
    grep 'SHA-256 digest' <<<"$report" | head -n 1 | sed 's/^/    /'
}

# Signs with the release key, which no other part of the build is told about:
# Gradle would write the password into its build folder and caches.
# find_key says at once what is missing, before anything is built.
key_store="" key_alias="" key_password=""
find_key() {
    local dir properties scratch
    if [ -n "${ANDROID_KEYSTORE_FILE:-}${ANDROID_KEYSTORE_BASE64:-}" ]; then # CI
        [ -n "${ANDROID_KEYSTORE_PASSWORD:-}" ] || die "ANDROID_KEYSTORE_PASSWORD is not set. See $guide"
        key_password="$ANDROID_KEYSTORE_PASSWORD"
        key_alias="${ANDROID_KEY_ALIAS:-ferry}"
        key_store="${ANDROID_KEYSTORE_FILE:-}"
        if [ -z "$key_store" ]; then
            scratch="$(mktemp -d)"
            # shellcheck disable=SC2064  # the folder as it is now
            trap "rm -rf '$scratch'" EXIT
            key_store="$scratch/release.p12"
            (umask 077 && printf '%s' "$ANDROID_KEYSTORE_BASE64" | base64 --decode >"$key_store")
        fi
    else
        dir="${FERRY_KEY_DIR:-$HOME/.config/ferry}"
        properties="$dir/android-release.properties"
        [ -f "$properties" ] || die "there is no release key ($properties). The owner makes it, once: make android-key. See $guide"
        [ -n "$(find "$properties" -perm 600)" ] || die "other users can read $properties. Run: chmod 600 $properties"
        key_store="$(sed -n 's/^storeFile=//p' "$properties")"
        key_alias="$(sed -n 's/^keyAlias=//p' "$properties")"
        key_password="$(sed -n 's/^storePassword=//p' "$properties")"
        [ -n "$key_alias" ] && [ -n "$key_password" ] || die "$properties has no keyAlias or no storePassword."
    fi
    [ -f "$key_store" ] || die "the release key is not at $key_store."
}

sign() { # sign IN OUT
    android_java
    say "Signing $(basename "$2")"
    # From the environment of this one command: an argument shows in the process list.
    FERRY_STORE_PASSWORD="$key_password" "$ANDROID_HOME/build-tools/$ANDROID_BUILD_TOOLS/apksigner" sign \
        --ks "$key_store" --ks-type PKCS12 --ks-key-alias "$key_alias" --ks-pass env:FERRY_STORE_PASSWORD \
        --v1-signing-enabled false --v2-signing-enabled true --v3-signing-enabled true --v4-signing-enabled false \
        --out "$2" "$1" || die "the APK could not be signed."
}

case "$mode" in
build)
    libs "${ANDROID_ABIS:-}"
    notices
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
    notices
    gradle :app:assembleDebug
    say "Installing on $serial"
    adb -s "$serial" install -r "$outputs/debug/app-debug.apk"
    adb -s "$serial" shell am start -W -n "$app_id/$FERRY_BUNDLE_ID.MainActivity"
    ;;
test)
    host_library
    notices
    gradle :core:testDebugUnitTest :app:testDebugUnitTest
    ;;
connected-test)
    android_sdk
    choose_device
    CONFIG=debug
    libs "$(device_abi)"
    notices
    export ANDROID_SERIAL="$serial"
    if [ -n "${ONLY:-}" ]; then
        gradle :app:connectedDebugAndroidTest "-Pandroid.testInstrumentationRunnerArguments.class=$ONLY"
    else
        gradle :app:connectedDebugAndroidTest
    fi
    ;;
drive-walk)
    android_sdk
    choose_device
    [ "$(adb -s "$serial" shell getprop ro.boot.qemu | tr -d '\r')" = 1 ] ||
        die "android-drive-walk starts from a fresh install, so it runs only in an emulator, and $serial is not one."
    CONFIG=debug
    apk="${2:-}"
    if [ -z "$apk" ]; then
        libs "$(device_abi)"
        notices
        gradle :app:assembleDebug
        apk="$outputs/debug/app-debug.apk"
    fi
    [ -f "$apk" ] || die "there is no APK at $apk."
    package="$("$ANDROID_HOME/build-tools/$ANDROID_BUILD_TOOLS/aapt2" dump packagename "$apk")"
    [ "$package" = "$FERRY_BUNDLE_ID.debug" ] || die "$apk is not a debug build, and only those can be told of the stand-in."
    cargo build --manifest-path "$ROOT/core/Cargo.toml" -p ferry-store --features drive --example drive_stand_in
    form="${FORM:-phone}"
    FORM="$form" python3 -B "$ROOT/scripts/android/drive_walk.py" "$serial" "$apk" "$package" \
        "$ANDROID/build/drive-walk-failed.png" "${CARGO_TARGET_DIR:-$ROOT/core/target}/debug/examples/drive_stand_in" \
        "$ANDROID/build/drive-walk/$form"
    ;;
walk | *-walk)
    android_sdk
    choose_device
    # It removes Ferry's debug copy first, with everything it knows: never from a phone.
    # Asked of the device: an emulator on Windows is reached by an address, not a name.
    [ "$(adb -s "$serial" shell getprop ro.boot.qemu | tr -d '\r')" = 1 ] ||
        die "android-walk starts from a fresh install, so it runs only in an emulator, and $serial is not one."
    apk="${2:-}"
    if [ -z "$apk" ]; then
        CONFIG=debug
        libs "$(device_abi)"
        notices
        gradle :app:assembleDebug
        apk="$outputs/debug/app-debug.apk"
    fi
    [ -f "$apk" ] || die "there is no APK at $apk"
    package="$("$ANDROID_HOME/build-tools/$ANDROID_BUILD_TOOLS/aapt2" dump packagename "$apk")"
    say "Walking $(basename "$apk") ($package)"
    mkdir -p "$ANDROID/build"
    if [ "$mode" != walk ]; then
        part="${mode%-walk}"
        part="${part//-/_}"
        PYTHONDONTWRITEBYTECODE=1 python3 "$ROOT/scripts/android/walk_$part.py" "$serial" "$apk" "$package" \
            "$ANDROID/build/walk-failed.png" "$ANDROID/build/$part"
        exit
    fi
    PYTHONDONTWRITEBYTECODE=1 python3 "$ROOT/scripts/android/walk.py" "$serial" "$apk" "$package" "$ANDROID/build/walk-failed.png"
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
    android_sdk
    find_key
    CONFIG=release
    version="$(ferry_version)"
    out="$ROOT/dist/ferry-$version.apk"
    libs
    notices
    gradle :app:assembleRelease
    mkdir -p "$ROOT/dist"
    rm -f "$out" "$out.sha256"
    sign "$outputs/release/app-release-unsigned.apk" "$out"
    (cd "$ROOT/dist" && printf '%s  %s\n' "$(sha256 "ferry-$version.apk")" "ferry-$version.apk" >"ferry-$version.apk.sha256")
    echo "Wrote dist/ferry-$version.apk and its checksum. Next: make android-verify"
    ;;
verify)
    apk="${2:-}"
    if [ -z "$apk" ] && [ -n "${UNSIGNED:-}" ]; then
        apk="$outputs/release/app-release-unsigned.apk"
        CONFIG=release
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
*) die "usage: app.sh build|run|test|connected-test|walk|drive-walk|lint|fmt|release|verify|screenshot" ;;
esac
