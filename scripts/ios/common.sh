#!/usr/bin/env bash
# Shared by the scripts in scripts/ios/. Source it; do not run it.
# shellcheck source=scripts/lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"

APPLE="$ROOT/apple"
PROJECT="$APPLE/Ferry.xcodeproj"
SCHEME="Ferry"
# IOS_BUILD_DIR moves derived data and test results somewhere else, so two
# people (or two agents) building this checkout at once do not undo each
# other's work. The generated project stays where it is.
BUILD_DIR="${IOS_BUILD_DIR:-$APPLE/build}"
DERIVED="$BUILD_DIR/DerivedData"
export APPLE PROJECT SCHEME BUILD_DIR DERIVED

need_mac() {
    [ "$(uname -s)" = "Darwin" ] || die "this needs a Mac with Xcode. This is $(uname -s)."
    have xcodebuild || die "xcodebuild is not installed. Install Xcode $XCODE_FOR_DEPLOYMENT_TARGET or later."
}

# xcb ARGS...: xcodebuild on the project, quiet unless VERBOSE=1. Warnings
# and errors are always shown. When quiet, the compiler invocations that
# xcodebuild repeats after an error (one line, thousands of characters) are
# cut short.
xcb() {
    if [ -n "${VERBOSE:-}" ]; then
        xcodebuild -project "$PROJECT" -scheme "$SCHEME" -derivedDataPath "$DERIVED" \
            -skipPackagePluginValidation -skipMacroValidation "$@"
    else
        xcodebuild -project "$PROJECT" -scheme "$SCHEME" -derivedDataPath "$DERIVED" \
            -skipPackagePluginValidation -skipMacroValidation -quiet "$@" 2>&1 |
            awk '{ if (length($0) > 1000) print substr($0, 1, 300) " ... (cut; VERBOSE=1 shows all)"; else print }'
    fi
}

# The team ID, from the environment or from Signing.xcconfig. Empty when
# neither has one. Never printed by these scripts (SPEC §25).
team_id() {
    if [ -n "${APPLE_TEAM_ID:-}" ]; then
        printf '%s\n' "$APPLE_TEAM_ID"
    elif [ -f "$APPLE/Config/Signing.xcconfig" ]; then
        sed -n 's/^[[:space:]]*DEVELOPMENT_TEAM[[:space:]]*=[[:space:]]*\([A-Z0-9]*\).*/\1/p' \
            "$APPLE/Config/Signing.xcconfig" | head -n 1
    fi
}
