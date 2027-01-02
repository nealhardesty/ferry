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
if grep -q '_ssh\._tcp' <<<"$(plist NSBonjourServices)" && grep -q '_sftp-ssh\._tcp' <<<"$(plist NSBonjourServices)"; then
    good "NSBonjourServices lists _ssh._tcp and _sftp-ssh._tcp"
else
    bad "NSBonjourServices does not list _ssh._tcp and _sftp-ssh._tcp: finding computers would find none"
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
    bad "UIBackgroundModes is missing: scheduled sync (SPEC §19.4) needs fetch and processing"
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
# Scheduled sync (SPEC §19.4): both modes, and every identifier a task is
# submitted under. The system refuses a request whose identifier is not
# listed, and says so only at run time.
for mode in fetch processing; do
    grep -q "$mode" <<<"$modes" || bad "UIBackgroundModes lacks '$mode' (SPEC §19.4)"
done
permitted="$(plist BGTaskSchedulerPermittedIdentifiers)"
missing_ids=0
for id in "$FERRY_BUNDLE_ID.refresh" "$FERRY_BUNDLE_ID.sync" "$FERRY_BUNDLE_ID.sync.now.*"; do
    if ! grep -Fxq "    $id" <<<"$permitted"; then
        bad "BGTaskSchedulerPermittedIdentifiers lacks $id: the system would refuse that task"
        missing_ids=1
    fi
    # The identifier in the plist is the one the code submits under.
    grep -Fq "${id%.\*}" "$work/words" || bad "the binary never names the task $id"
done
[ "$missing_ids" = 0 ] && good "the three background task identifiers are permitted (refresh, sync, sync.now.*)"
# The named-network condition (SPEC §19.3): the string iOS shows when Ferry
# asks for location, and the entitlement, in the source (an unsigned build
# carries no entitlements to look at).
if [ -n "$(plist NSLocationWhenInUseUsageDescription)" ]; then
    good "NSLocationWhenInUseUsageDescription"
else
    bad "NSLocationWhenInUseUsageDescription is missing: asking to read the Wi-Fi name would end the app"
fi
if has NSLocationAlwaysAndWhenInUseUsageDescription; then
    bad "an always-location string is declared: Ferry asks for location while in use only (SPEC §19.3)"
fi
grep -q 'com.apple.developer.networking.wifi-info' "$APPLE/Ferry/Resources/Ferry.entitlements" ||
    bad "Ferry.entitlements lacks Access Wi-Fi Information (SPEC §19.3)"
# Live Activities (SPEC §21.5), updated by the app itself: no push.
if [ "$(plist NSSupportsLiveActivities)" = "true" ]; then
    good "NSSupportsLiveActivities"
else
    bad "NSSupportsLiveActivities is not YES: Sync Now could show no Live Activity"
fi
if grep -q 'aps-environment' "$APPLE/Ferry/Resources/Ferry.entitlements" || grep -q 'remote-notification' <<<"$modes"; then
    bad "push is declared: Ferry's notifications and Live Activities are all local (SPEC §21.4)"
fi
# Links (SPEC §21.3).
if grep -q 'ferry' <<<"$(plist 'CFBundleURLTypes:0:CFBundleURLSchemes')"; then
    good "the ferry link scheme is declared"
else
    bad "CFBundleURLTypes does not declare the ferry scheme: the Live Activity's tap would go nowhere"
fi
# The Google Drive wizard (SPEC §8.5): the camera for a QR code, the one
# document type, and the link that carries a client ID.
if [ -n "$(plist NSCameraUsageDescription)" ]; then
    good "NSCameraUsageDescription"
else
    bad "NSCameraUsageDescription is missing: Scan a QR Code in the Google Drive wizard would end the app"
fi
doc_types="$(plist 'CFBundleDocumentTypes:0:LSItemContentTypes')"
backup_types="$(plist 'CFBundleDocumentTypes:1:LSItemContentTypes')"
if grep -q 'com.apple.property-list' <<<"$doc_types" && grep -q 'com.roadwaffle.ferry.age-file' <<<"$backup_types" &&
    ! has 'CFBundleDocumentTypes:2' && [ "$(plist 'CFBundleDocumentTypes:1:LSHandlerRank')" = "Alternate" ]; then
    good "two document types, a property list and a protected backup, as an alternate handler"
else
    bad "CFBundleDocumentTypes must hold the property list and the .age file alone (SPEC §19.2): a type Ferry cannot open is a reason for review to refuse it"
fi
[ "$(plist 'CFBundleDocumentTypes:0:LSHandlerRank')" = "Alternate" ] ||
    bad "the property list type must be an Alternate handler: Ferry is nobody's default for it"
if grep -Fq 'google-client' "$work/words"; then
    good "the binary answers ferry://google-client"
else
    bad "the binary never names the google-client link (SPEC §21.3)"
fi
# A client ID is never part of the app (D-10, SPEC §25).
if grep -Eq '[0-9]{6,}-[0-9a-z]{32}\.apps\.googleusercontent\.com' "$work/words"; then
    bad "the binary holds something with the shape of a Google client ID"
else
    good "no Google client ID is in the binary"
fi
if has LSApplicationQueriesSchemes; then
    bad "LSApplicationQueriesSchemes is declared: Ferry asks about no other app's scheme (SPEC §8.8)"
fi
# Shortcuts actions (SPEC §21.1): the build's metadata for them.
if [ -d "$app/Metadata.appintents" ]; then
    good "App Intents metadata is in the bundle"
else
    bad "Metadata.appintents is missing: Ferry's actions would not appear in Shortcuts"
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
# libgit2 is GPLv2 with a linking exception; the generated list below knows
# only its Rust binding.
if grep -q 'LINKING EXCEPTION' "$app/Acknowledgements-libgit2.txt" 2>/dev/null; then
    good "libgit2's licence is in the bundle"
else
    bad "Acknowledgements-libgit2.txt is missing from the bundle: libgit2's licence must ship with it"
fi
if grep -q 'Copyright' "$app/Acknowledgements-SwiftTerm.txt" 2>/dev/null; then
    good "SwiftTerm's notice is in the bundle"
else
    bad "Acknowledgements-SwiftTerm.txt is missing from the bundle: the terminal's licence requires its notice"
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
for word in FerryGit FerryGitHubCode FerryGitGivenBack FerryListAfterTouch FerryPreviewCore FerryPreviewScenario FerryFreshStart FerrySyncSeed FerryOpen FerryOpenURL FerryQuickDestination FerrySheet \
    FerrySettings FerryBrowse FerrySyncs FerryTransfers FerryICloud FerryICloudSeed FerryRestore FerryDrafts \
    FerryPreviewSkipping FerryPreviewExtras PretendCloudDrive PretendICloudAccount \
    FerryShow FerryPicks FerryBiometrics FerryShareInbox FerrySidebar MemoryPinVault \
    FerryWifi FerryTailscale FerryNotifications FerryWake FerryPreviewStandings FerryNoticeStays FerryPressStall FerryMobileData FerryActivityDemo \
    PreviewWorld launch-receipt PreviewGit PreviewSetup PreviewSyncs PreviewBackground RecordingNotificationCentre \
    RecordingTaskScheduler RecordingActivities 'UI Test From'; do
    if grep -q "$word" "$work/words"; then
        bad "the release binary holds '$word', which belongs to debug builds only"
        leftovers=1
    fi
done
[ "$leftovers" = 0 ] && good "no test launch arguments, stand-in core or sample files in the binary"
if grep -q 'XCTest' "$work/undefined"; then bad "the binary links XCTest"; fi

# ---- The share extension (SPEC §19.1, §21.6) -------------------------------------
appex="$app/PlugIns/FerryShare.appex"
if [ -d "$appex" ] && [ -f "$appex/FerryShare" ]; then
    xplist() { /usr/libexec/PlistBuddy -c "Print :$1" "$appex/Info.plist" 2>/dev/null || true; }
    good "share extension is embedded (PlugIns/FerryShare.appex)"
    [ "$(xplist CFBundleIdentifier)" = "$FERRY_BUNDLE_ID.share" ] ||
        bad "the share extension's bundle identifier is '$(xplist CFBundleIdentifier)', not $FERRY_BUNDLE_ID.share"
    # App Store Connect refuses an extension whose version or build is not its app's.
    if [ "$(xplist CFBundleShortVersionString)" = "$(plist CFBundleShortVersionString)" ] &&
        [ "$(xplist CFBundleVersion)" = "$(plist CFBundleVersion)" ]; then
        good "the extension has the app's version and build"
    else
        bad "the extension is $(xplist CFBundleShortVersionString) ($(xplist CFBundleVersion)); the app is $(plist CFBundleShortVersionString) ($(plist CFBundleVersion))"
    fi
    [ "$(xplist NSExtension:NSExtensionPointIdentifier)" = "com.apple.share-services" ] ||
        bad "the extension is not a share extension"
    rule="$(xplist NSExtension:NSExtensionAttributes:NSExtensionActivationRule)"
    if grep -q 'TRUEPREDICATE' <<<"$rule" || [ -z "$rule" ]; then
        bad "the share extension's activation rule is missing or TRUEPREDICATE: App Store review refuses it"
    else
        good "the share extension says what it accepts"
    fi
    [ "$(xplist ITSAppUsesNonExemptEncryption)" = "false" ] ||
        bad "the share extension lacks ITSAppUsesNonExemptEncryption NO"
    [ -f "$appex/PrivacyInfo.xcprivacy" ] || bad "the share extension has no privacy manifest (SPEC §19.2: one in each target)"
    # The extension never links the core (ARCHITECTURE §10): it has a small
    # memory allowance, and two programs must not open one database.
    nm -u "$appex/FerryShare" >"$work/appex-undefined" 2>/dev/null || true
    strings -a "$appex/FerryShare" >"$work/appex-words"
    if grep -q 'uniffi_ferry\|ferry_ffi' "$work/appex-undefined" "$work/appex-words"; then
        bad "the share extension links the core"
    else
        good "the share extension does not link the core ($(($(wc -c <"$appex/FerryShare") / 1024)) KB)"
    fi
    /usr/libexec/PlistBuddy -c "Print :NSPrivacyAccessedAPITypes" "$appex/PrivacyInfo.xcprivacy" >"$work/appex-declared" 2>/dev/null || true
    xneeds() {
        if grep -Eq "$2" "$work/appex-undefined" && ! grep -q "NSPrivacyAccessedAPICategory$1" "$work/appex-declared"; then
            bad "the share extension uses a $1 API and its privacy manifest does not declare it"
        fi
    }
    xneeds FileTimestamp '_(stat|lstat|fstat|fstatat|getattrlist|getattrlistbulk|fgetattrlist)$'
    xneeds DiskSpace '_(statfs|statvfs|fstatfs|fstatvfs)$'
    xneeds UserDefaults 'NSUserDefaults'
    xneeds SystemBootTime '_mach_absolute_time$'
    # The app group is in both targets' entitlements, in the source: an
    # unsigned build carries none to look at.
    for f in "$APPLE/Ferry/Resources/Ferry.entitlements" "$APPLE/FerryShare/FerryShare.entitlements"; do
        grep -q "group.$FERRY_BUNDLE_ID" "$f" || bad "${f#"$ROOT"/} does not name the app group"
    done
else
    bad "the share extension is not in the bundle (PlugIns/FerryShare.appex)"
fi

# ---- The widget extension (SPEC §19.1, §21.5) ---------------------------------------
widgets="$app/PlugIns/FerryWidgets.appex"
if [ -d "$widgets" ] && [ -f "$widgets/FerryWidgets" ]; then
    wplist() { /usr/libexec/PlistBuddy -c "Print :$1" "$widgets/Info.plist" 2>/dev/null || true; }
    good "widget extension is embedded (PlugIns/FerryWidgets.appex)"
    [ "$(wplist CFBundleIdentifier)" = "$FERRY_BUNDLE_ID.widgets" ] ||
        bad "the widget extension's bundle identifier is '$(wplist CFBundleIdentifier)', not $FERRY_BUNDLE_ID.widgets"
    if [ "$(wplist CFBundleShortVersionString)" = "$(plist CFBundleShortVersionString)" ] &&
        [ "$(wplist CFBundleVersion)" = "$(plist CFBundleVersion)" ]; then
        good "the widget extension has the app's version and build"
    else
        bad "the widget extension is $(wplist CFBundleShortVersionString) ($(wplist CFBundleVersion)); the app is $(plist CFBundleShortVersionString) ($(plist CFBundleVersion))"
    fi
    [ "$(wplist NSExtension:NSExtensionPointIdentifier)" = "com.apple.widgetkit-extension" ] ||
        bad "the widget extension is not a WidgetKit extension"
    [ "$(wplist ITSAppUsesNonExemptEncryption)" = "false" ] ||
        bad "the widget extension lacks ITSAppUsesNonExemptEncryption NO"
    [ -f "$widgets/PrivacyInfo.xcprivacy" ] || bad "the widget extension has no privacy manifest (SPEC §19.2: one in each target)"
    nm -u "$widgets/FerryWidgets" >"$work/widgets-undefined" 2>/dev/null || true
    strings -a "$widgets/FerryWidgets" >"$work/widgets-words"
    if grep -q 'uniffi_ferry\|ferry_ffi' "$work/widgets-undefined" "$work/widgets-words"; then
        bad "the widget extension links the core"
    else
        good "the widget extension does not link the core ($(($(wc -c <"$widgets/FerryWidgets") / 1024)) KB)"
    fi
    /usr/libexec/PlistBuddy -c "Print :NSPrivacyAccessedAPITypes" "$widgets/PrivacyInfo.xcprivacy" >"$work/widgets-declared" 2>/dev/null || true
    wneeds() {
        if grep -Eq "$2" "$work/widgets-undefined" && ! grep -q "NSPrivacyAccessedAPICategory$1" "$work/widgets-declared"; then
            bad "the widget extension uses a $1 API and its privacy manifest does not declare it"
        fi
    }
    wneeds FileTimestamp '_(stat|lstat|fstat|fstatat|getattrlist|getattrlistbulk|fgetattrlist)$'
    wneeds DiskSpace '_(statfs|statvfs|fstatfs|fstatvfs)$'
    wneeds UserDefaults 'NSUserDefaults'
    wneeds SystemBootTime '_mach_absolute_time$'
    grep -q "group.$FERRY_BUNDLE_ID" "$APPLE/FerryWidgets/FerryWidgets.entitlements" ||
        bad "apple/FerryWidgets/FerryWidgets.entitlements does not name the app group"
    if grep -q 'aps-environment' "$APPLE/FerryWidgets/FerryWidgets.entitlements"; then
        bad "the widget extension declares push: its Live Activity is updated by the app (SPEC §21.5)"
    fi
else
    bad "the widget extension is not in the bundle (PlugIns/FerryWidgets.appex)"
fi

echo "    Executable:    $(($(wc -c <"$binary") / 1024)) KB"
[ "$failed" = 0 ] || die "this build is not fit to release. See above."
echo "The release build is fit to archive."
