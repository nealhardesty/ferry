#!/usr/bin/env bash
# make ios-release-check: is a release build fit to send to TestFlight?
#
#   release-check.sh [Ferry.app]
#
# Looks at a built app (by default the unsigned release build for a device
# that `make ios-build DEVICE=generic CONFIG=release` leaves) and fails,
# naming each thing, if:
#
#   - Info.plist lacks a declaration a feature needs (SPEC §19.2), or its
#     version and build are not the ones VERSION and the commit count give;
#   - the export-compliance answer is missing (SPEC §19.7);
#   - the privacy manifest is absent, or does not declare a required-reason
#     API the binary links;
#   - the app icon or the launch screen is missing;
#   - the binary still holds something only a debug build may: a launch
#     argument of the tests, the stand-in core, its sample files.
#
# Signs nothing and uploads nothing.
set -euo pipefail
# shellcheck source=scripts/ios/common.sh
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"

need_mac
app="${1:-$DERIVED/Build/Products/Release-iphoneos/Ferry.app}"
[ -d "$app" ] || die "no app at ${app#"$ROOT"/}. Run make ios-build DEVICE=generic CONFIG=release."
binary="$app/Ferry"
[ -f "$binary" ] || die "the app has no executable."

# Searched as files: `printf | grep -q` under pipefail fails when grep stops
# reading early, which it does on a large input.
work="$(mktemp -d "${TMPDIR:-/tmp}/ferry-release-check.XXXXXX")"
trap 'rm -rf "$work"' EXIT
nm -u "$binary" >"$work/undefined" 2>/dev/null || true
strings -a "$binary" >"$work/words"

failed=0
bad() {
    printf '    %sno%s   %s\n' "$RED" "$RESET" "$*" >&2
    failed=1
}
good() { printf '    ok   %s\n' "$*"; }

plist() { /usr/libexec/PlistBuddy -c "Print :$1" "$app/Info.plist" 2>/dev/null || true; }
has() { /usr/libexec/PlistBuddy -c "Print :$1" "$app/Info.plist" >/dev/null 2>&1; }

say "Checking ${app#"$ROOT"/}"

# ---- Version (SPEC §24.1) ----------------------------------------------------
want_version="$(sed 's/-.*//' "$ROOT/VERSION")"
want_build="$("$ROOT/scripts/version.sh" build-number)"
if [ "$(plist CFBundleShortVersionString)" = "$want_version" ]; then
    good "version $(plist CFBundleShortVersionString), from VERSION"
else
    bad "version is '$(plist CFBundleShortVersionString)'; VERSION says $want_version"
fi
if [ "$(plist CFBundleVersion)" = "$want_build" ]; then
    good "build $(plist CFBundleVersion), the commit count"
else
    bad "build is '$(plist CFBundleVersion)'; the commit count is $want_build (commit, then build again)"
fi
[ "$(plist CFBundleIdentifier)" = "$FERRY_BUNDLE_ID" ] || bad "bundle identifier is '$(plist CFBundleIdentifier)'"

# ---- Declarations (SPEC §19.2) ------------------------------------------------
for key in NSFaceIDUsageDescription NSLocalNetworkUsageDescription; do
    if [ -n "$(plist "$key")" ]; then good "$key"; else bad "$key is missing: the system ends the app when the feature is used"; fi
done
if grep -q '_smb\._tcp' <<<"$(plist NSBonjourServices)"; then
    good "NSBonjourServices lists _smb._tcp"
else
    bad "NSBonjourServices does not list _smb._tcp: finding SMB servers would find none"
fi
if [ "$(plist ITSAppUsesNonExemptEncryption)" = "false" ]; then
    good "ITSAppUsesNonExemptEncryption is NO (SPEC §19.7)"
else
    bad "ITSAppUsesNonExemptEncryption is '$(plist ITSAppUsesNonExemptEncryption)': an upload would wait for an answer"
fi
if has UILaunchScreen; then good "launch screen"; else bad "UILaunchScreen is missing: the app would run letterboxed"; fi
# iPad multitasking needs all four orientations and a launch screen.
pad="$(plist 'UISupportedInterfaceOrientations~ipad')"
ways=0
for way in Portrait PortraitUpsideDown LandscapeLeft LandscapeRight; do
    if grep -q "UIInterfaceOrientation$way\$" <<<"$pad"; then
        ways=$((ways + 1))
    else
        bad "iPad orientation $way is missing: the app could not share the screen"
    fi
done
[ "$ways" = 4 ] && good "all four iPad orientations"
has UIRequiresFullScreen && bad "UIRequiresFullScreen is set: no Split View or Slide Over on iPad"

# A background mode with nothing behind it is a review question and a
# promise the app does not keep (SPEC §19.2). Each mode needs its code.
modes="$(plist UIBackgroundModes)"
if [ -z "$modes" ]; then
    good "no background mode declared (nothing runs in the background yet)"
else
    if grep -Eq 'fetch|processing' <<<"$modes"; then
        if grep -q 'BGTaskScheduler' "$work/undefined" && has BGTaskSchedulerPermittedIdentifiers; then
            good "background tasks are declared and BGTaskScheduler is linked"
        else
            bad "UIBackgroundModes asks for background tasks and the binary never uses BGTaskScheduler"
        fi
    fi
    if grep -q 'audio' <<<"$modes" && ! grep -q 'AVAudioSession' "$work/undefined"; then
        bad "UIBackgroundModes asks for audio and the binary never uses AVAudioSession"
    fi
fi
# Ferry's folder in iCloud Drive (SPEC §8.2): the container the code asks
# for is the one the Files app is told to show.
if grep -q 'iCloud.com.roadwaffle.ferry' <<<"$(plist NSUbiquitousContainers)"; then
    good "NSUbiquitousContainers names Ferry's iCloud container"
else
    bad "NSUbiquitousContainers does not name iCloud.com.roadwaffle.ferry: Ferry's folder would not show in Files"
fi
# The licences of the editor's packages ask for their notices (ARCHITECTURE §14).
if [ -s "$app/Acknowledgements.txt" ] && grep -q 'Runestone' "$app/Acknowledgements.txt"; then
    good "third-party notices are in the bundle"
else
    bad "Acknowledgements.txt is missing from the bundle: the packages' licences require their notices"
fi
# The Rust crates linked into the core ask the same, and MPL-2.0 asks that
# their source's address be given (SPEC §19.8). The file is generated by
# make ios-notices; an empty or half-made one is as bad as none.
if [ -s "$app/CoreAcknowledgements.json" ] &&
    notices="$(python3 "$ROOT/scripts/ios/notices.py" check "$app/CoreAcknowledgements.json" 2>&1)"; then
    good "the core's licence notices are in the bundle ($notices)"
else
    bad "CoreAcknowledgements.json is missing from the bundle or incomplete: ${notices:-run make ios-notices}"
fi

# ---- Icon ----------------------------------------------------------------------
if [ -n "$(plist 'CFBundleIcons:CFBundlePrimaryIcon:CFBundleIconName')" ] && [ -f "$app/Assets.car" ] &&
    ls "$app"/AppIcon*.png >/dev/null 2>&1; then
    good "app icon ($(plist 'CFBundleIcons:CFBundlePrimaryIcon:CFBundleIconName'), iPhone and iPad)"
else
    bad "the app icon is missing from the bundle"
fi
has 'CFBundleIcons~ipad' || bad "no iPad icon in the bundle"

# ---- Privacy manifest (SPEC §19.2) ----------------------------------------------
manifest="$app/PrivacyInfo.xcprivacy"
if [ -f "$manifest" ]; then
    good "privacy manifest"
    /usr/libexec/PlistBuddy -c "Print :NSPrivacyAccessedAPITypes" "$manifest" >"$work/declared" 2>/dev/null || true
    # needs CATEGORY PATTERN: the binary links one of these, so the manifest must say why.
    needs() {
        if grep -Eq "$2" "$work/undefined"; then
            if grep -q "NSPrivacyAccessedAPICategory$1" "$work/declared"; then
                good "declares $1"
            else
                bad "the binary uses a $1 API and the privacy manifest does not declare it"
            fi
        fi
    }
    needs FileTimestamp '_(stat|lstat|fstat|fstatat|getattrlist|getattrlistbulk|fgetattrlist)$'
    needs DiskSpace '_(statfs|statvfs|fstatfs|fstatvfs)$'
    needs UserDefaults 'NSUserDefaults'
    needs SystemBootTime '_mach_absolute_time$'
else
    bad "PrivacyInfo.xcprivacy is not in the bundle"
fi

# ---- Nothing of a debug build -----------------------------------------------------
# The tests' launch arguments, the stand-in core and its sample files.
leftovers=0
for word in FerryPreviewCore FerryPreviewScenario FerryFreshStart FerrySyncSeed FerryOpen FerrySheet \
    FerrySettings FerryBrowse FerrySyncs FerryTransfers FerryICloud FerryICloudSeed FerryRestore FerryDrafts \
    FerryPreviewSkipping FerryPreviewExtras PretendCloudDrive PretendICloudAccount \
    PreviewWorld PreviewSetup PreviewSyncs 'UI Test From'; do
    if grep -q "$word" "$work/words"; then
        bad "the release binary holds '$word', which belongs to debug builds only"
        leftovers=1
    fi
done
[ "$leftovers" = 0 ] && good "no test launch arguments, stand-in core or sample files in the binary"
if grep -q 'XCTest' "$work/undefined"; then bad "the binary links XCTest"; fi

echo "    Executable:    $(($(wc -c <"$binary") / 1024)) KB"
[ "$failed" = 0 ] || die "this build is not fit to release. See above."
echo "The release build is fit to archive."
