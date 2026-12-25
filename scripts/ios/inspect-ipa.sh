#!/usr/bin/env bash
# Says what is in a package, without naming who signed it:
#   inspect-ipa.sh <Ferry.ipa>
# Version and build, the kind of signing identity, the kind of profile, the
# entitlements, and the sizes. Fails if the package is not signed for
# distribution or lacks an entitlement the app declares.
set -euo pipefail
# shellcheck source=scripts/ios/common.sh
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"

ipa="${1:-}"
[ -f "$ipa" ] || die "usage: inspect-ipa.sh <path to .ipa>"
work="$(mktemp -d "${TMPDIR:-/tmp}/ferry-ipa.XXXXXX")"
trap 'rm -rf "$work"' EXIT

unzip -q "$ipa" -d "$work"
app="$(find "$work/Payload" -maxdepth 1 -name '*.app' | head -n 1)"
[ -d "$app" ] || die "the package holds no app."

plist() { /usr/libexec/PlistBuddy -c "Print :$1" "$app/Info.plist" 2>/dev/null || true; }
echo "    Bundle:        $(plist CFBundleIdentifier)"
echo "    Version:       $(plist CFBundleShortVersionString) ($(plist CFBundleVersion))"
echo "    Minimum iOS:   $(plist MinimumOSVersion)"

codesign --verify --strict "$app" || die "the app's signature does not verify."
# "Authority=Apple Distribution: Name (TEAM)": keep the kind, drop the rest.
kind="$(codesign -dvv "$app" 2>&1 | sed -n 's/^Authority=\([^:]*\):.*/\1/p' | head -n 1)"
echo "    Signed with:   ${kind:-unknown}"

entitlements="$work/entitlements.plist"
codesign -d --entitlements - --xml "$app" 2>/dev/null >"$entitlements" || true
ent() { /usr/libexec/PlistBuddy -c "Print :$1" "$entitlements" 2>/dev/null || true; }
echo "    get-task-allow: $(ent get-task-allow | sed 's/^$/absent/')"
echo "    App groups:    $(ent com.apple.security.application-groups | tr -d '\n' | tr -s ' ')"
echo "    iCloud:        $(ent com.apple.developer.icloud-container-identifiers | tr -d '\n' | tr -s ' ') $(ent com.apple.developer.icloud-services | tr -d '\n' | tr -s ' ')"
echo "    Package size:  $(($(wc -c <"$ipa") / 1024)) KB"
echo "    Executable:    $(($(wc -c <"$app/$(plist CFBundleExecutable)") / 1024)) KB"

case "$kind" in
"Apple Distribution" | "iPhone Distribution") ;;
*) die "the package is not signed for distribution (signed with: ${kind:-nothing})." ;;
esac
[ "$(ent get-task-allow)" != "true" ] || die "the package allows debugging (get-task-allow); it is not a distribution build."
grep -q "group.$FERRY_BUNDLE_ID" <<<"$(ent com.apple.security.application-groups)" ||
    die "the package lacks the app group entitlement."
grep -q "iCloud.$FERRY_BUNDLE_ID" <<<"$(ent com.apple.developer.icloud-container-identifiers)" ||
    die "the package lacks the iCloud container entitlement."
[ -f "$app/embedded.mobileprovision" ] || die "the package has no provisioning profile."
