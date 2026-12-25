#!/usr/bin/env bash
# make doctor: checks the toolchain and reports what is missing.
#
# Tools are grouped by the first phase that needs them. A tool needed now
# (the core, phase 1) fails the check when it is missing. A tool that only a
# later phase needs is reported and does not fail, unless STRICT=1.
set -euo pipefail
# shellcheck source=scripts/lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

STRICT="${STRICT:-}"
missing_now=0
missing_later=0

# row STATUS NAME FOUND WANT NOTE
row() {
    local colour="$RESET"
    case "$1" in
    ok) colour="$GREEN" ;;
    MISSING | OLD) colour="$RED" ;;
    later | warn) colour="$YELLOW" ;;
    esac
    printf '  %s%-8s%s %-22s %-16s %-14s %s\n' "$colour" "$1" "$RESET" "$2" "$3" "$4" "$5"
}

# check NAME WHEN MIN FOUND HINT
#   WHEN: "now" or a phase number. MIN: minimum version or "-".
#   FOUND: the version found, "yes" when only presence matters, or empty.
check() {
    local name="$1" when="$2" min="$3" found="$4" hint="$5" status="ok"
    if [ -z "$found" ]; then
        status="MISSING"
    elif [ "$min" != "-" ] && [ "$found" != "yes" ] && ! ver_ge "$found" "$min"; then
        status="OLD"
    fi
    if [ "$status" = "ok" ]; then
        row ok "$name" "$found" "$([ "$min" = "-" ] && echo "" || echo ">= $min")" ""
        return
    fi
    if [ "$when" = "now" ]; then
        missing_now=$((missing_now + 1))
        row "$status" "$name" "${found:--}" "$([ "$min" = "-" ] && echo "" || echo ">= $min")" "$hint"
    else
        missing_later=$((missing_later + 1))
        row later "$name" "${found:--}" "$([ "$min" = "-" ] && echo "" || echo ">= $min")" "phase $when. $hint"
    fi
}

version_of() { first_version "$("$@" 2>/dev/null | head -n 1 || true)"; }

channel="$(rust_channel)"
cd "$ROOT"

printf '%sFerry doctor%s  (%s, %s)\n' "$BOLD" "$RESET" "$(uname -s)" "$(uname -m)"

# ---- Needed now: the core and the repository checks ------------------------
printf '\n%sCore and repository (needed now)%s\n' "$BOLD" "$RESET"

check git now - "$(have git && version_of git --version)" "install git"
check "make" now 3.81 "$(version_of make --version)" "GNU Make"
check rustup now - "$(have rustup && version_of rustup --version)" "https://rustup.rs"

rustc_found=""
if have rustup && grep -q "^$channel" <<<"$(rustup toolchain list 2>/dev/null)"; then
    rustc_found="$(version_of rustc --version)"
fi
check "rust $channel" now "$RUST_MSRV" "$rustc_found" "make setup"
check rustfmt now - "$([ -n "$rustc_found" ] && cargo fmt --version >/dev/null 2>&1 && echo yes)" "make setup"
check clippy now - "$([ -n "$rustc_found" ] && cargo clippy --version >/dev/null 2>&1 && echo yes)" "make setup"
check cargo-deny now - "$(have cargo-deny && version_of cargo-deny --version)" "make setup"
check cargo-audit now - "$(have cargo-audit && version_of cargo-audit --version)" "make setup"
check git-cliff now "$GIT_CLIFF_MIN" "$(have git-cliff && version_of git-cliff --version)" "make setup"
check python3 now 3.8 "$(have python3 && version_of python3 --version)" "used by make docs-lint"

# ---- Useful now, not required ----------------------------------------------
printf '\n%sRecommended%s\n' "$BOLD" "$RESET"

optional() {
    if [ -n "$2" ]; then row ok "$1" "$2" "" ""; else row warn "$1" "-" "" "$3"; fi
}
optional shellcheck "$(have shellcheck && shellcheck --version | sed -n 's/^version: //p')" "make setup. Without it, scripts-lint checks syntax only"
optional actionlint "$(have actionlint && version_of actionlint -version)" "make setup. Without it, workflows are not linted"
optional gh "$(have gh && version_of gh --version)" "https://cli.github.com. Needed for make github-release"
docker_state=""
if have docker; then
    if docker info >/dev/null 2>&1; then docker_state="$(version_of docker --version)"; else docker_state=""; fi
fi
if have docker && [ -z "$docker_state" ]; then
    row warn docker "not running" "" "start Docker before make stores-up"
else
    optional docker "$docker_state" "needed for make stores-up and test-stores"
fi

# ---- Phase 2: the iPhone and iPad app --------------------------------------
printf '\n%siOS app (phase 2)%s\n' "$BOLD" "$RESET"
if [ "$(uname -s)" = "Darwin" ]; then
    xcode="$(have xcodebuild && version_of xcodebuild -version)"
    check Xcode 2 "$XCODE_MIN" "$xcode" "install Xcode from the App Store"
    if [ -n "$xcode" ] && ! ver_ge "$xcode" "$XCODE_FOR_DEPLOYMENT_TARGET"; then
        row warn "iOS $IOS_DEPLOYMENT_TARGET SDK" "Xcode $xcode" ">= $XCODE_FOR_DEPLOYMENT_TARGET" "the deployment target is iOS $IOS_DEPLOYMENT_TARGET (SPEC §27)"
    fi
    installed_targets="$(rustup target list --installed --toolchain "$channel" 2>/dev/null || true)"
    for t in $IOS_RUST_TARGETS; do
        check "$t" 2 - "$(grep -qx "$t" <<<"$installed_targets" && echo yes)" "make setup"
    done
    check xcodegen 2 "$XCODEGEN_MIN" "$(have xcodegen && version_of xcodegen --version)" "make setup. Writes apple/Ferry.xcodeproj"
    check rsvg-convert 2 - "$(have rsvg-convert && version_of rsvg-convert --version)" "make setup. Renders the app icon"
    check swift-format 2 - "$(xcrun --find swift-format >/dev/null 2>&1 && echo yes)" "ships with Xcode. Used by make ios-lint"
    # The app cannot be installed on a simulator older than its deployment
    # target, and Xcode does not always come with its own runtime (SPEC §27).
    sim_runtime="$(xcrun simctl list runtimes 2>/dev/null | sed -n 's/^iOS \([0-9][0-9.]*\) .*/\1/p' | sort -t. -k1,1n -k2,2n | tail -n 1)"
    check "iOS simulator" 2 "$IOS_DEPLOYMENT_TARGET" "$sim_runtime" "xcodebuild -downloadPlatform iOS (about 9 GB)"
    if [ -f "$ROOT/apple/Config/Signing.xcconfig" ]; then
        row ok "Signing.xcconfig" "present" "" ""
    else
        row warn "Signing.xcconfig" "-" "" "only needed to sign: copy apple/Config/Signing.xcconfig.example (make ios-archive)"
    fi
else
    row later "Xcode" "-" "" "the iOS app can only be built on a Mac"
fi

# ---- Phase 4: the Android app ----------------------------------------------
printf '\n%sAndroid app (phase 4)%s\n' "$BOLD" "$RESET"
java_found=""
if have java && java -version >/dev/null 2>&1; then
    java_found="$(first_version "$(java -version 2>&1 | head -n 1)")"
fi
check JDK 4 "$JDK_MIN" "$java_found" "install a JDK, such as Temurin $JDK_MIN"

sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
if [ -z "$sdk" ] && [ -d "$HOME/Library/Android/sdk" ]; then sdk="$HOME/Library/Android/sdk"; fi
if [ -z "$sdk" ] && [ -d "$HOME/Android/Sdk" ]; then sdk="$HOME/Android/Sdk"; fi
check "Android SDK" 4 - "$([ -n "$sdk" ] && [ -d "$sdk/platform-tools" ] && echo yes)" "install Android Studio or the command-line tools"
if [ -n "$sdk" ] && [ -z "${ANDROID_HOME:-}" ]; then
    row warn ANDROID_HOME "unset" "" "found an SDK at $sdk; export ANDROID_HOME so builds find it"
fi

ndk_found=""
ndk_root="${ANDROID_NDK_HOME:-}"
if [ -z "$ndk_root" ] && [ -n "$sdk" ] && [ -d "$sdk/ndk" ]; then
    # The newest NDK under the SDK. Directory names are versions, e.g. 28.2.13676358.
    ndk_root="$(find "$sdk/ndk" -mindepth 1 -maxdepth 1 -type d 2>/dev/null | sort -t. -k1,1n -k2,2n -k3,3n | tail -n 1)"
fi
if [ -n "$ndk_root" ] && [ -f "$ndk_root/source.properties" ]; then
    ndk_found="$(sed -n 's/^Pkg.Revision *= *//p' "$ndk_root/source.properties")"
fi
check "Android NDK" 4 "$ANDROID_NDK_MIN" "$ndk_found" "install NDK r$ANDROID_NDK_MIN or later with sdkmanager"
check cargo-ndk 4 "$CARGO_NDK_VERSION" "$(have cargo-ndk && version_of cargo ndk --version)" "make setup"
installed_targets="$(rustup target list --installed --toolchain "$channel" 2>/dev/null || true)"
for t in $ANDROID_RUST_TARGETS; do
    check "$t" 4 - "$(grep -qx "$t" <<<"$installed_targets" && echo yes)" "make setup"
done

# ---- Verdict ---------------------------------------------------------------
echo
if [ "$missing_now" -gt 0 ]; then
    printf '%s%d needed now and missing.%s Run make setup, then make doctor again.\n' "$RED" "$missing_now" "$RESET"
    exit 1
fi
if [ "$missing_later" -gt 0 ]; then
    printf '%sReady for the core.%s %d item(s) are needed only by later phases.\n' "$GREEN" "$RESET" "$missing_later"
    if [ -n "$STRICT" ]; then
        echo "STRICT is set, so this counts as a failure."
        exit 1
    fi
    exit 0
fi
printf '%sEverything is here.%s\n' "$GREEN" "$RESET"
