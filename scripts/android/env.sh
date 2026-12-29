#!/usr/bin/env bash
# Finds the JDK, the Android SDK and the NDK, so that no make target needs
# anything set in a shell profile. Source it; do not run it.
#
#   . scripts/android/env.sh      then call what you need:
#   android_java     sets and exports JAVA_HOME, or stops saying what to do
#   android_sdk      sets and exports ANDROID_HOME, and puts adb on PATH
#   android_ndk      sets and exports ANDROID_NDK_HOME, the pinned version
#
# A variable already set in the environment wins. The find_ functions only
# look: they print what they found, or nothing (make doctor uses them).
#
# Two folders may be moved off the system disk by setting them in the
# environment; the tools read them themselves:
#   GRADLE_USER_HOME   Gradle's downloads and caches (default ~/.gradle)
#   ANDROID_AVD_HOME   the emulator's devices (default ~/.android/avd)
# shellcheck source=scripts/lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"

ANDROID="$ROOT/android"
export ANDROID

# java_version HOME: the version of the JDK there, or nothing.
java_version() {
    [ -x "$1/bin/javac" ] || return 0
    first_version "$("$1/bin/java" -version 2>&1 | head -n 1)"
}

# The first JDK new enough: JAVA_HOME, then the pinned Homebrew one (it is
# "keg-only", so macOS's own java_home does not list it), then what the
# system knows of. Java 8 calls itself 1.8, which ver_ge refuses as it should.
find_java_home() {
    local home v
    for home in "${JAVA_HOME:-}" \
        "/opt/homebrew/opt/$JDK_FORMULA" "/usr/local/opt/$JDK_FORMULA" \
        "$(/usr/libexec/java_home 2>/dev/null || true)" \
        /usr/lib/jvm/*21* /usr/lib/jvm/*17* \
        /opt/homebrew/opt/openjdk /usr/local/opt/openjdk; do
        [ -n "$home" ] || continue
        v="$(java_version "$home")"
        if [ -n "$v" ] && ver_ge "$v" "$JDK_MIN"; then
            printf '%s\n' "$home"
            return 0
        fi
    done
}

find_android_sdk() {
    local dir
    for dir in "${ANDROID_HOME:-}" "${ANDROID_SDK_ROOT:-}" "$HOME/Library/Android/sdk" "$HOME/Android/Sdk"; do
        if [ -n "$dir" ] && [ -d "$dir" ]; then
            printf '%s\n' "$dir"
            return 0
        fi
    done
}

# find_android_ndk SDK: the pinned NDK, or nothing.
find_android_ndk() {
    if [ -f "$1/ndk/$ANDROID_NDK_VERSION/source.properties" ]; then
        printf '%s\n' "$1/ndk/$ANDROID_NDK_VERSION"
    fi
}

# The architecture of the emulator's image: an emulator is only fast, and on
# most machines only runs, with the processor's own.
emulator_abi() {
    case "$(uname -m)" in arm64 | aarch64) echo arm64-v8a ;; *) echo x86_64 ;; esac
}

# The pinned system image for this machine, as sdkmanager names it.
android_system_image() { printf '%s;%s\n' "$ANDROID_SYSTEM_IMAGE" "$(emulator_abi)"; }

# sdk_path PACKAGE: where sdkmanager puts it, inside the SDK.
sdk_path() { printf '%s\n' "$1" | tr ';' '/'; }

# sha256 FILE: Linux has sha256sum; a Mac may have only shasum.
sha256() {
    if have sha256sum; then sha256sum "$1"; else shasum -a 256 "$1"; fi | awk '{ print $1 }'
}

# find_sdkmanager SDK
find_sdkmanager() {
    if [ -x "$1/cmdline-tools/latest/bin/sdkmanager" ]; then
        printf '%s\n' "$1/cmdline-tools/latest/bin/sdkmanager"
    else
        command -v sdkmanager || true
    fi
}

android_java() {
    JAVA_HOME="$(find_java_home)"
    [ -n "$JAVA_HOME" ] || die "no JDK $JDK_MIN or later was found. Run make android-setup."
    export JAVA_HOME
}

android_sdk() {
    ANDROID_HOME="$(find_android_sdk)"
    [ -n "$ANDROID_HOME" ] || die "the Android SDK was not found. Run make android-setup."
    export ANDROID_HOME
    # An old name for the same thing: Gradle warns when the two differ.
    unset ANDROID_SDK_ROOT
    PATH="$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$PATH"
    export PATH
}

android_ndk() {
    [ -n "${ANDROID_HOME:-}" ] || android_sdk
    ANDROID_NDK_HOME="$(find_android_ndk "$ANDROID_HOME")"
    [ -n "$ANDROID_NDK_HOME" ] || die "the Android NDK $ANDROID_NDK_VERSION is not installed. Run make android-setup."
    export ANDROID_NDK_HOME
}
