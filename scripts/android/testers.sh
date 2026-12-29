#!/usr/bin/env bash
# Hands a published Android release to the testers, through Firebase App
# Distribution: they get an email with a link and install from there.
#
#   testers.sh [VERSION]    default: the newest apk-v release on GitHub
#
# It builds nothing. It takes the APK from the GitHub release, checks it
# against the release's checksum, and sends that very file with its notes.
# Nothing of Firebase's is in the app (SPEC §14.4).
#
#   DRY=1        stops before anything is sent
#
# Which Firebase app and which testers is not in the repository (SPEC §25):
# ~/.config/ferry/firebase.properties holds two lines,
#
#   app=1:<number>:android:<id>
#   group=<the alias of a group of testers>
#
# Signing in, once: make android-testers-sign-in
set -euo pipefail
# shellcheck source=scripts/android/env.sh
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

repo=nealhardesty/ferry
settings="${FERRY_FIREBASE:-$HOME/.config/ferry/firebase.properties}"

firebase() {
    if [ -n "${FIREBASE_CLI:-}" ]; then
        "$FIREBASE_CLI" "$@"
    else
        have npx || die "npx is missing: install Node.js 22 or later."
        npx --yes "firebase-tools@$FIREBASE_TOOLS_VERSION" "$@"
    fi
}

if [ "${1:-}" = sign-in ]; then
    firebase login
    exit
fi

setting() { sed -n "s/^$1=//p" "$settings" | head -1 | tr -d ' \r'; }
[ -f "$settings" ] || die "$settings is missing. The top of scripts/android/testers.sh says what it holds."
app="$(setting app)"
group="$(setting group)"
[[ "$app" =~ ^1:[0-9]+:android:[0-9a-f]+$ ]] || die "app= in $settings is not the ID of an Android app in Firebase."
[ -n "$group" ] || die "group= in $settings names no group of testers."
have gh || die "the GitHub CLI (gh) is not installed: https://cli.github.com"

tag="${1:+apk-v${1#apk-v}}"
if [ -z "$tag" ]; then
    tag="$(gh release list --repo "$repo" --exclude-drafts --limit 30 --json tagName,publishedAt \
        --jq '[.[]|select(.tagName|startswith("apk-v"))]|sort_by(.publishedAt)|last|.tagName // empty')"
    [ -n "$tag" ] || die "GitHub has no published Android release."
fi
draft="$(gh release view "$tag" --repo "$repo" --json isDraft --jq .isDraft)" || die "GitHub has no release $tag."
[ "$draft" = false ] || die "$tag is a draft. Publish it first: testers get what is public, and nothing else."

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
gh release download "$tag" --repo "$repo" --dir "$work" --pattern '*.apk' --pattern '*.apk.sha256'
apk="ferry-${tag#apk-v}.apk"
(cd "$work" && shasum -a 256 -c "$apk.sha256" >/dev/null) || die "$apk does not match its checksum."
gh release view "$tag" --repo "$repo" --json body --jq .body >"$work/notes.md"
note "$apk, as published in $tag; its checksum is right"

if [ -n "${DRY:-}" ]; then
    echo "DRY=1: nothing was sent."
    exit 0
fi
firebase appdistribution:distribute "$work/$apk" --app "$app" --groups "$group" --release-notes-file "$work/notes.md"
