#!/usr/bin/env bash
# make ios-archive, ios-export, ios-validate, ios-upload (ARCHITECTURE §12.2).
#
#   release.sh archive    a release archive, signed: apple/build/Ferry.xcarchive
#   release.sh export     the archive as a package for TestFlight:
#                         dist/ios/Ferry-<version>-<build>.ipa
#   release.sh validate   asks App Store Connect whether it would accept the
#                         package. Uploads nothing
#   release.sh upload     uploads the package to TestFlight
#
# Signing is Xcode's automatic signing (-allowProvisioningUpdates): Xcode
# registers the App ID's capabilities, signs the export with a distribution
# certificate that Apple holds ("cloud signing") and creates the provisioning
# profile. There is no certificate or profile to keep as a secret. The same
# holds for each target in the archive: the app, its share extension
# (com.roadwaffle.ferry.share) and its widget extension
# (com.roadwaffle.ferry.widgets) each get an App ID and a profile, made on the
# first signed archive, which is why the key needs the Admin role. What
# authorises it is IOS_SIGNING:
#
#   key       an App Store Connect API key with the Admin role. What CI
#             uses, and the default whenever a key ID is known.
#   account   the Apple account signed in to Xcode on this Mac. The default
#             when there is no key, and the way round a key that xcodebuild
#             will not take yet: a key made forty minutes earlier was refused
#             ("Authentication failed: Make sure a bearer token was
#             provided") while App Store Connect itself accepted it, and was
#             taken ten minutes later (SPEC §27).
#
# What it needs, and where each may come from:
#
#   The team ID          APPLE_TEAM_ID, or DEVELOPMENT_TEAM in
#                        apple/Config/Signing.xcconfig (not in git), or, with
#                        a key, looked up from the App ID
#   The API key's ID     APP_STORE_CONNECT_KEY_ID
#   The issuer ID        APP_STORE_CONNECT_ISSUER_ID
#   The key itself       one of: APP_STORE_CONNECT_API_KEY_BASE64 (the .p8
#                        file, base64: what CI uses); APP_STORE_CONNECT_API_KEY_PATH;
#                        or ~/.appstoreconnect/private_keys/AuthKey_<ID>.p8
#
# The key is always needed to validate and to upload; to archive and export
# only when IOS_SIGNING is key.
#
# On a laptop, ~/.config/ferry/dev.env (or the file FERRY_DEV_ENV names) may
# define these as KEY=value lines; the environment wins. Nothing here prints
# a value of any of them.
#
# UNSIGNED=1 makes `archive` build without signing, to prove the release
# build on a machine with no credentials. Such an archive cannot be exported.
set -euo pipefail
# shellcheck source=scripts/ios/common.sh
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"

need_mac
action="${1:-}"
ARCHIVE="$BUILD_DIR/Ferry.xcarchive"
EXPORT_DIR="$BUILD_DIR/export"
OUT_DIR="$ROOT/dist/ios"
KEY_FILE=""
KEY_TEMP=""

cleanup() {
    if [ -n "$KEY_TEMP" ]; then rm -rf "$KEY_TEMP"; fi
}
trap cleanup EXIT

# Reads dev.env for whatever the environment did not already set.
load_dev_env() {
    local file="${FERRY_DEV_ENV:-$HOME/.config/ferry/dev.env}" line key value
    [ -f "$file" ] || return 0
    while IFS= read -r line || [ -n "$line" ]; do
        case "$line" in
        '' | '#'*) continue ;;
        esac
        line="${line#export }"
        key="${line%%=*}"
        value="${line#*=}"
        case "$key" in
        APPLE_TEAM_ID | APP_STORE_CONNECT_KEY_ID | APP_STORE_CONNECT_ISSUER_ID | \
            APP_STORE_CONNECT_API_KEY_PATH | APP_STORE_CONNECT_API_KEY_BASE64) ;;
        *) continue ;;
        esac
        # Strip one pair of surrounding quotes.
        case "$value" in
        \"*\") value="${value#\"}" value="${value%\"}" ;;
        \'*\') value="${value#\'}" value="${value%\'}" ;;
        esac
        if [ -z "$(eval "printf '%s' \"\${$key:-}\"")" ]; then
            export "$key=$value"
        fi
    done <"$file"
}

# Sets KEY_FILE, or leaves it empty. Says nothing.
find_key() {
    local id="${APP_STORE_CONNECT_KEY_ID:-}"
    KEY_FILE=""
    [ -n "$id" ] || return 0
    if [ -n "${APP_STORE_CONNECT_API_KEY_BASE64:-}" ]; then
        KEY_TEMP="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/ferry-key.XXXXXX")"
        chmod 700 "$KEY_TEMP"
        KEY_FILE="$KEY_TEMP/AuthKey_$id.p8"
        (
            umask 077
            printf '%s' "$APP_STORE_CONNECT_API_KEY_BASE64" | base64 --decode >"$KEY_FILE"
        ) || die "APP_STORE_CONNECT_API_KEY_BASE64 is not valid base64."
        grep -q "PRIVATE KEY" "$KEY_FILE" || die "APP_STORE_CONNECT_API_KEY_BASE64 does not decode to a .p8 private key."
    elif [ -n "${APP_STORE_CONNECT_API_KEY_PATH:-}" ]; then
        KEY_FILE="$APP_STORE_CONNECT_API_KEY_PATH"
    elif [ -f "$HOME/.appstoreconnect/private_keys/AuthKey_$id.p8" ]; then
        KEY_FILE="$HOME/.appstoreconnect/private_keys/AuthKey_$id.p8"
    fi
}

# Fails, naming every missing piece at once.
require_key() {
    local missing=""
    [ -n "${APP_STORE_CONNECT_KEY_ID:-}" ] || missing="$missing
  APP_STORE_CONNECT_KEY_ID      the API key's ID"
    [ -n "${APP_STORE_CONNECT_ISSUER_ID:-}" ] || missing="$missing
  APP_STORE_CONNECT_ISSUER_ID   the issuer ID of the App Store Connect team"
    if [ -z "$KEY_FILE" ]; then
        missing="$missing
  the key file                  APP_STORE_CONNECT_API_KEY_BASE64, APP_STORE_CONNECT_API_KEY_PATH,
                                or ~/.appstoreconnect/private_keys/AuthKey_<ID>.p8"
    elif [ ! -f "$KEY_FILE" ]; then
        die "the App Store Connect API key file does not exist: $KEY_FILE"
    fi
    if [ -n "$missing" ]; then
        die "'make ios-$action' needs an App Store Connect API key, and this is missing:$missing
See the top of scripts/ios/release.sh and ARCHITECTURE §12.4."
    fi
}

require_team() {
    TEAM="$(team_id)"
    if [ -z "$TEAM" ] && [ -n "$KEY_FILE" ] && [ -f "$KEY_FILE" ]; then
        # The App ID's prefix is the team ID, and the key can read it.
        TEAM="$(APP_STORE_CONNECT_API_KEY_PATH="$KEY_FILE" python3 "$ROOT/scripts/ios/asc.py" team-id "$FERRY_BUNDLE_ID" || true)"
    fi
    case "$TEAM" in
    '' | XXXXXXXXXX)
        die "'make ios-$action' needs the team ID: set APPLE_TEAM_ID, or copy apple/Config/Signing.xcconfig.example to Signing.xcconfig and fill it in. (UNSIGNED=1 make ios-archive builds without one.)"
        ;;
    esac
}

# How signing is authorised: sets MODE and AUTH (the xcodebuild arguments).
signing() {
    MODE="${IOS_SIGNING:-}"
    if [ -z "$MODE" ]; then
        if [ -n "${CI:-}" ] || [ -n "${APP_STORE_CONNECT_KEY_ID:-}" ]; then MODE="key"; else MODE="account"; fi
    fi
    case "$MODE" in
    key)
        require_key
        AUTH="-allowProvisioningUpdates -authenticationKeyPath $KEY_FILE -authenticationKeyID $APP_STORE_CONNECT_KEY_ID -authenticationKeyIssuerID $APP_STORE_CONNECT_ISSUER_ID"
        HOW="the App Store Connect API key"
        ;;
    account)
        AUTH="-allowProvisioningUpdates"
        HOW="the account signed in to Xcode"
        ;;
    *) die "IOS_SIGNING must be key or account, not '$MODE'" ;;
    esac
}

archive_info() { # archive_info KEY
    /usr/libexec/PlistBuddy -c "Print :ApplicationProperties:$1" "$ARCHIVE/Info.plist" 2>/dev/null || true
}

ipa_path() {
    local version build
    version="$(archive_info CFBundleShortVersionString)"
    build="$(archive_info CFBundleVersion)"
    echo "$OUT_DIR/Ferry-$version-$build.ipa"
}

latest_ipa() {
    local ipa=""
    if [ -d "$ARCHIVE" ]; then ipa="$(ipa_path)"; fi
    if [ -z "$ipa" ] || [ ! -f "$ipa" ]; then
        # shellcheck disable=SC2012  # names here are ours: no odd characters
        ipa="$(ls -t "$OUT_DIR"/Ferry-*.ipa 2>/dev/null | head -n 1 || true)"
    fi
    [ -n "$ipa" ] && [ -f "$ipa" ] || die "there is no package to send. Run make ios-archive ios-export first."
    echo "$ipa"
}

load_dev_env
find_key

case "$action" in
archive)
    [ -d "$PROJECT" ] || die "apple/Ferry.xcodeproj is missing. Run make ios-project."
    rm -rf "$ARCHIVE"
    if [ -n "${UNSIGNED:-}" ]; then
        say "Archiving Ferry without signing (it cannot be exported)"
        xcb -configuration Release -destination "generic/platform=iOS" -archivePath "$ARCHIVE" \
            CODE_SIGNING_ALLOWED=NO archive
    else
        signing
        require_team
        say "Archiving Ferry (automatic signing, authorised by $HOW)"
        # shellcheck disable=SC2086  # $AUTH is a word list; no value in it has spaces
        xcb -configuration Release -destination "generic/platform=iOS" -archivePath "$ARCHIVE" \
            $AUTH DEVELOPMENT_TEAM="$TEAM" CODE_SIGN_STYLE=Automatic archive
    fi
    [ -d "$ARCHIVE" ] || die "xcodebuild did not write the archive."
    echo "Archived Ferry $(archive_info CFBundleShortVersionString) ($(archive_info CFBundleVersion)): ${ARCHIVE#"$ROOT"/}"
    ;;

export)
    [ -d "$ARCHIVE" ] || die "there is no archive. Run make ios-archive first."
    if [ -z "$(archive_info SigningIdentity)" ]; then
        die "the archive is unsigned (it was made with UNSIGNED=1) and cannot be exported. Run make ios-archive."
    fi
    signing
    require_team
    # The committed options carry no team; add it for this run only.
    options="$BUILD_DIR/ExportOptions.plist"
    cp "$APPLE/Config/ExportOptions.plist" "$options"
    /usr/libexec/PlistBuddy -c "Add :teamID string $TEAM" "$options" >/dev/null
    /usr/libexec/PlistBuddy -c "Add :signingStyle string automatic" "$options" >/dev/null
    rm -rf "$EXPORT_DIR"
    say "Exporting the package for TestFlight"
    quiet="-quiet"
    if [ -n "${VERBOSE:-}" ]; then quiet=""; fi
    # The export packs the .ipa with /usr/bin/rsync, which starts its other
    # half as plain "rsync" from PATH. If that finds Homebrew's rsync, the two
    # disagree about Apple's -E option and the export ends in "Copy failed"
    # (SPEC §27). So the system's directories go first for this one command.
    # shellcheck disable=SC2086  # $AUTH and $quiet are word lists
    PATH="/usr/bin:/bin:/usr/sbin:/sbin:$PATH" xcodebuild -exportArchive -archivePath "$ARCHIVE" -exportPath "$EXPORT_DIR" \
        -exportOptionsPlist "$options" $AUTH $quiet
    rm -f "$options"
    exported="$(find "$EXPORT_DIR" -maxdepth 1 -name '*.ipa' | head -n 1)"
    [ -n "$exported" ] || die "xcodebuild did not write a package."
    ipa="$(ipa_path)"
    mkdir -p "$OUT_DIR"
    cp "$exported" "$ipa"
    "$ROOT/scripts/ios/inspect-ipa.sh" "$ipa"
    echo "Wrote ${ipa#"$ROOT"/}"
    ;;

validate)
    require_key
    ipa="$(latest_ipa)"
    say "Asking App Store Connect to validate ${ipa##*/} (nothing is uploaded)"
    xcrun altool --validate-app "$ipa" --api-key "$APP_STORE_CONNECT_KEY_ID" \
        --api-issuer "$APP_STORE_CONNECT_ISSUER_ID" --p8-file-path "$KEY_FILE"
    ;;

upload)
    require_key
    ipa="$(latest_ipa)"
    say "Uploading ${ipa##*/} to TestFlight"
    xcrun altool --upload-package "$ipa" --api-key "$APP_STORE_CONNECT_KEY_ID" \
        --api-issuer "$APP_STORE_CONNECT_ISSUER_ID" --p8-file-path "$KEY_FILE" --show-progress
    echo "Uploaded. The build appears in TestFlight once Apple has processed it."
    ;;

status)
    require_key
    APP_STORE_CONNECT_API_KEY_PATH="$KEY_FILE" python3 "$ROOT/scripts/ios/asc.py" builds "$FERRY_BUNDLE_ID"
    ;;

*)
    die "usage: release.sh archive|export|validate|upload|status"
    ;;
esac
