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

# The share extension (SPEC §19.1): signed the same way, in the same app
# group as the app (or the inbox it writes is one the app never reads), and
# at the app's version and build (App Store Connect refuses any other).
appex="$app/PlugIns/FerryShare.appex"
[ -d "$appex" ] || die "the package has no share extension (PlugIns/FerryShare.appex)."
xplist() { /usr/libexec/PlistBuddy -c "Print :$1" "$appex/Info.plist" 2>/dev/null || true; }
codesign --verify --strict "$appex" || die "the share extension's signature does not verify."
xkind="$(codesign -dvv "$appex" 2>&1 | sed -n 's/^Authority=\([^:]*\):.*/\1/p' | head -n 1)"
codesign -d --entitlements - --xml "$appex" 2>/dev/null >"$work/appex-entitlements.plist" || true
xent() { /usr/libexec/PlistBuddy -c "Print :$1" "$work/appex-entitlements.plist" 2>/dev/null || true; }
echo "    Extension:     $(xplist CFBundleIdentifier) $(xplist CFBundleShortVersionString) ($(xplist CFBundleVersion)), signed with ${xkind:-unknown}"
[ "$(xplist CFBundleIdentifier)" = "$FERRY_BUNDLE_ID.share" ] ||
    die "the share extension's bundle identifier is '$(xplist CFBundleIdentifier)', not $FERRY_BUNDLE_ID.share."
[ "$(xplist CFBundleShortVersionString)" = "$(plist CFBundleShortVersionString)" ] &&
    [ "$(xplist CFBundleVersion)" = "$(plist CFBundleVersion)" ] ||
    die "the share extension's version or build differs from the app's."
[ "$xkind" = "$kind" ] || die "the share extension is signed with '${xkind:-nothing}', the app with '$kind'."
[ "$(xent get-task-allow)" != "true" ] || die "the share extension allows debugging (get-task-allow)."
grep -q "group.$FERRY_BUNDLE_ID" <<<"$(xent com.apple.security.application-groups)" ||
    die "the share extension lacks the app group entitlement: it could not reach the inbox."
[ -f "$appex/embedded.mobileprovision" ] || die "the share extension has no provisioning profile."

# The widget extension (SPEC §19.1, §21.5): signed the same way, in the same
# app group, at the app's version and build.
widgets="$app/PlugIns/FerryWidgets.appex"
[ -d "$widgets" ] || die "the package has no widget extension (PlugIns/FerryWidgets.appex)."
wplist() { /usr/libexec/PlistBuddy -c "Print :$1" "$widgets/Info.plist" 2>/dev/null || true; }
codesign --verify --strict "$widgets" || die "the widget extension's signature does not verify."
wkind="$(codesign -dvv "$widgets" 2>&1 | sed -n 's/^Authority=\([^:]*\):.*/\1/p' | head -n 1)"
codesign -d --entitlements - --xml "$widgets" 2>/dev/null >"$work/widgets-entitlements.plist" || true
went() { /usr/libexec/PlistBuddy -c "Print :$1" "$work/widgets-entitlements.plist" 2>/dev/null || true; }
echo "    Extension:     $(wplist CFBundleIdentifier) $(wplist CFBundleShortVersionString) ($(wplist CFBundleVersion)), signed with ${wkind:-unknown}"
[ "$(wplist CFBundleIdentifier)" = "$FERRY_BUNDLE_ID.widgets" ] ||
    die "the widget extension's bundle identifier is '$(wplist CFBundleIdentifier)', not $FERRY_BUNDLE_ID.widgets."
[ "$(wplist CFBundleShortVersionString)" = "$(plist CFBundleShortVersionString)" ] &&
    [ "$(wplist CFBundleVersion)" = "$(plist CFBundleVersion)" ] ||
    die "the widget extension's version or build differs from the app's."
[ "$wkind" = "$kind" ] || die "the widget extension is signed with '${wkind:-nothing}', the app with '$kind'."
[ "$(went get-task-allow)" != "true" ] || die "the widget extension allows debugging (get-task-allow)."
grep -q "group.$FERRY_BUNDLE_ID" <<<"$(went com.apple.security.application-groups)" ||
    die "the widget extension lacks the app group entitlement."
[ -f "$widgets/embedded.mobileprovision" ] || die "the widget extension has no provisioning profile."
# Access Wi-Fi Information (SPEC §19.3): in the app's signature, or the
# named-network condition can never read a name.
[ "$(ent com.apple.developer.networking.wifi-info)" = "true" ] ||
    die "the package lacks the Access Wi-Fi Information entitlement (SPEC §19.3)."
