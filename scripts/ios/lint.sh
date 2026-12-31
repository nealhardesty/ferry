#!/usr/bin/env bash
# make ios-lint, make ios-fmt.
#
#   lint.sh check    everything below
#   lint.sh format   rewrites the Swift sources in place
#
# What is checked:
#   1. Nothing that identifies a developer account is in the committed
#      project: no team ID, no provisioning profile, no signing identity
#      (SPEC §25). This part runs anywhere, Linux included.
#   2. The property lists and the string catalogue parse.
#   3. The system's page view controller is nowhere in the app: it can end it
#      within a swipe (SPEC §27, 2026-12-30). `PageRow` turns pages.
#   4. `swift format lint --strict`, with apple/.swift-format. It ships with
#      Xcode; where there is no Swift toolchain it is skipped, loudly.
set -euo pipefail
# shellcheck source=scripts/ios/common.sh
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"

mode="${1:-check}"
cd "$ROOT"
sources="apple/Ferry apple/FerryShare apple/FerryWidgets apple/Shared apple/SharedActivity apple/FerryTests apple/FerryUITests"

swift_format() {
    if have xcrun && xcrun --find swift-format >/dev/null 2>&1; then
        xcrun swift-format "$@"
    elif have swift-format; then
        swift-format "$@"
    else
        return 127
    fi
}

if [ "$mode" = "format" ]; then
    # shellcheck disable=SC2086  # a deliberate word list
    swift_format format --in-place --recursive --configuration apple/.swift-format $sources ||
        die "swift-format is not available. It ships with Xcode."
    echo "Formatted the Swift sources."
    exit 0
fi
[ "$mode" = "check" ] || die "usage: lint.sh check|format"

failed=0

say "Checking that nothing in apple/ identifies a developer account"
tracked="$(git ls-files apple; git diff --cached --name-only --diff-filter=ACMR -- apple)"
tracked="$(printf '%s\n' "$tracked" | sort -u)"
while IFS= read -r f; do
    [ -n "$f" ] && [ -f "$f" ] || continue
    case "$f" in
    *.png | *.jpg | *.pdf) continue ;;
    *.xcodeproj/*)
        echo "$f: the Xcode project is generated from apple/project.yml and must not be committed" >&2
        failed=1
        continue
        ;;
    apple/Config/Signing.xcconfig.example) continue ;;
    esac
    # A team ID set to a value; a profile by name or identifier; an identity
    # naming a person. Variables such as $(DEVELOPMENT_TEAM) are fine.
    if grep -nE '(DEVELOPMENT_TEAM|DevelopmentTeam|teamID)[^A-Za-z]*[=:>][^A-Z0-9$]*[A-Z0-9]{10}\b|PROVISIONING_PROFILE(_SPECIFIER)?[[:space:]]*=[[:space:]]*[^$[:space:]]|(Apple|iPhone) (Development|Distribution): ' "$f" >&2; then
        echo "$f: looks like a team ID, a provisioning profile or a signing identity (SPEC §25)" >&2
        failed=1
    fi
done <<LIST
$tracked
LIST

say "Checking property lists and the string catalogue"
for f in apple/Ferry/Resources/Info.plist apple/Ferry/Resources/Ferry.entitlements \
    apple/Ferry/Resources/PrivacyInfo.xcprivacy apple/Config/ExportOptions.plist \
    apple/FerryShare/Info.plist apple/FerryShare/FerryShare.entitlements apple/FerryShare/PrivacyInfo.xcprivacy \
    apple/FerryWidgets/Info.plist apple/FerryWidgets/FerryWidgets.entitlements \
    apple/FerryWidgets/PrivacyInfo.xcprivacy; do
    if ! python3 -c 'import plistlib, sys; plistlib.load(open(sys.argv[1], "rb"))' "$f"; then
        echo "$f does not parse" >&2
        failed=1
    fi
done
if ! python3 "$ROOT/scripts/ios/strings.py" check; then failed=1; fi

say "Checking that pages are turned by the app's own row"
if git grep --untracked -nE 'UIPageViewController\(|: *UIPageViewController|usePageViewController|\.tabViewStyle\(\.page' -- 'apple/Ferry/*.swift' 'apple/FerryShare/*.swift' 'apple/Shared/*.swift' >&2; then
    echo "the system's page view controller can end the app within a swipe (SPEC §27, 2026-12-30): use PageRow" >&2
    failed=1
fi

say "Checking Swift formatting"
# shellcheck disable=SC2086  # a deliberate word list
if swift_format lint --strict --recursive --configuration apple/.swift-format $sources; then
    :
elif [ $? -eq 127 ]; then
    printf '%sSKIP%s swift-format is not available here (it ships with Xcode): Swift formatting was not checked.\n' "$YELLOW" "$RESET"
else
    echo "Swift formatting differs. Run make ios-fmt." >&2
    failed=1
fi

[ "$failed" -eq 0 ] || exit 1
echo "The iOS sources pass."
