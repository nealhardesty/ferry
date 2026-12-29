#!/usr/bin/env bash
# Releases the Android app on GitHub, for people who install the APK by hand.
#
#   publish.sh [COMMIT]     default HEAD. make android-publish runs it
#
# It builds a commit, in a clean worktree of its own, and never the files
# being worked on. It runs the unit tests and lint, builds and signs the
# APK, checks the signature, the alignment and the version, and writes the
# checksum and the notes. Then it tags apk-v<version> and makes the release:
# always marked as a pre-release, and a draft unless PUBLISH=1.
#
#   DRY=1         stops before the tag; nothing leaves this computer
#   WALK=1        also walks the signed APK in the running emulator
#   PUBLISH=1     publishes at once
#   TAG_SUFFIX=2  another build of the same version, as apk-v<version>-2
#   DEVICE=       which emulator, when several are running
#   FERRY_KEY_DIR another folder with a key; only with DRY=1
#   ANDROID_PUBLISH_DIR   where it works (default dist/android-publish)
#
# It pushes nothing: the commit must be on GitHub already.
set -euo pipefail
# shellcheck source=scripts/android/env.sh
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

cd "$ROOT"
sha="$(git rev-parse --verify --quiet "${1:-HEAD}^{commit}")" || die "${1:-HEAD} is not a commit."
short="$(git rev-parse --short=7 "$sha")"
version="$(git show "$sha:VERSION" | tr -d ' \n')"
code="$(git rev-list --count "$sha")"
suffix="${TAG_SUFFIX:-}"
suffix="${suffix#-}"
[[ "$suffix" =~ ^[0-9A-Za-z.]*$ ]] || die "TAG_SUFFIX may hold letters, digits and dots, such as 2."
label="$version${suffix:+-$suffix}"
tag="apk-v$label"
work="${ANDROID_PUBLISH_DIR:-$ROOT/dist/android-publish}"
src="$work/src"
out="$work/$label"
name="ferry-$label.apk"
dry="${DRY:-}"

# ---- What can be refused before anything is built ---------------------------
[ "$(git rev-parse --is-shallow-repository)" = "false" ] || die "this is a shallow clone, so the build number would be wrong. Run: git fetch --unshallow"
if [ -n "${FERRY_KEY_DIR:-}" ] && [ -z "$dry" ]; then
    die "FERRY_KEY_DIR names a key for trials. A release is signed with the owner's: unset it, or use DRY=1."
fi
if [ -z "${ANDROID_KEYSTORE_FILE:-}${ANDROID_KEYSTORE_BASE64:-}" ]; then
    [ -f "${FERRY_KEY_DIR:-$HOME/.config/ferry}/android-release.properties" ] ||
        die "there is no release key. The owner makes it, once: make android-key"
fi
if [ -z "$dry" ]; then
    have gh || die "the GitHub CLI (gh) is not installed: https://cli.github.com"
    gh auth status >/dev/null 2>&1 || die "gh is not signed in. Run: gh auth login"
fi
git fetch --quiet --tags origin || die "GitHub cannot be reached, so nobody can say whether $tag is taken."
if git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
    die "$tag exists already. For another build of this version use TAG_SUFFIX=, such as TAG_SUFFIX=2."
fi
if have gh && gh release view "$tag" >/dev/null 2>&1; then
    die "GitHub has a release or a draft called $tag already. Delete the draft, or use TAG_SUFFIX=."
fi
if [ -z "$(git branch -r --list 'origin/*' --contains "$sha")" ]; then
    [ -n "$dry" ] || die "$short is not on GitHub. Push it first: the tag has to name a commit that is there."
    warn "$short is not on GitHub yet. The real release needs it there."
fi
while IFS= read -r previous; do
    [ -n "$previous" ] || continue
    before="$(git rev-list --count "$previous")"
    [ "$code" -gt "$before" ] || die "build $code is not newer than $previous's ($before): phones would refuse it."
done <<<"$(git tag -l 'apk-v*')"
say "Ferry $version (build $code) from $short, as $tag"

# ---- Build, in a worktree of its own ----------------------------------------
remove_source() { git -C "$ROOT" worktree remove --force "$src" >/dev/null 2>&1 || true; }
remove_source
rm -rf "$src" "$out"
mkdir -p "$out"
git worktree prune
git worktree add --quiet --detach "$src" "$sha"
trap remove_source EXIT
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$work/target}"
unset BUILD CONFIG ANDROID_ABIS

step() { # step LOG TARGET...: make, in the worktree
    local log="$out/$1.log"
    shift
    say "make $* (log: $log)"
    make -C "$src" "$@" >"$log" 2>&1 || {
        tail -n 40 "$log" >&2
        die "make $* failed. The whole log is in $log"
    }
}
step version version-check
step test android-test
step lint android-lint
step release android-release
step verify android-verify
[ -z "$(git -C "$src" status --porcelain)" ] || die "the build changed files that are in git: $(git -C "$src" status --porcelain | head -n 5)"

cp "$src/dist/ferry-$version.apk" "$out/$name"
hash="$(sha256 "$out/$name")"
[ "$hash" = "$(cut -d' ' -f1 "$src/dist/ferry-$version.apk.sha256")" ] || die "the checksum does not match the APK."
printf '%s  %s\n' "$hash" "$name" >"$out/$name.sha256"

# ---- What the APK says of itself --------------------------------------------
android_java
android_sdk
tools="$ANDROID_HOME/build-tools/$ANDROID_BUILD_TOOLS"
badging="$("$tools/aapt2" dump badging "$out/$name" | sed -n 1p)" # not head: it would break the pipe
case "$badging" in
"package: name='$FERRY_BUNDLE_ID' versionCode='$code' versionName='$version'"*) ;;
*) die "the APK is not $FERRY_BUNDLE_ID $version ($code): $badging" ;;
esac
certificate="$("$tools/apksigner" verify --print-certs "$out/$name" | sed -n 's/^Signer #1 certificate SHA-256 digest: //p')"
[ -n "$certificate" ] || die "the APK has no certificate."
tests="$(python3 - "$src" <<'PY'
import glob, sys
import xml.etree.ElementTree as ET
suites = [ET.parse(f).getroot() for f in glob.glob(sys.argv[1] + "/android/*/build/test-results/**/*.xml", recursive=True)]
total, skipped = (sum(int(s.get(k)) for s in suites) for k in ("tests", "skipped"))
assert total, "no unit test ran"
print(f"{total} unit tests, {skipped} skipped")
PY
)"

walked="This file was not opened on a phone or in an emulator."
if [ -n "${WALK:-}" ]; then
    "$ROOT/scripts/android/app.sh" walk "$out/$name" | tee "$out/walk.log"
    walked="$(sed -n 's/^ *walked: //p' "$out/walk.log")"
    [ -n "$walked" ] || die "the walk did not say what it ran on."
    walked="This file was installed and used from start to finish on $walked: files allowed, a Samba share added, a folder synced both ways, a deleted file found in the trash, Ferry closed and opened again."
fi

# ---- The notes --------------------------------------------------------------
bytes="$(wc -c <"$out/$name" | tr -d ' ')"
{
    git show "$sha:android/RELEASE-NOTES.md"
    cat <<END

### What was tested

- $tests, some of them over the real sync engine, on the computer that built it.
- $walked
- **Not on a real phone**, and not on Android 12 to 16.

### This file

| | |
|---|---|
| File | \`$name\`, $((bytes / 1048576)) MB |
| Version | $version, build $code, from commit $sha |
| SHA-256 | \`$hash\` |
| Signing certificate, SHA-256 | \`$certificate\` |

Every update has the same certificate. To check it: \`apksigner verify --print-certs $name\`.
END
} >"$out/notes.md"
note "$out/$name"
note "$out/notes.md"

# ---- Tag and release --------------------------------------------------------
set -- "$tag" "$out/$name" "$out/$name.sha256" --target "$sha" --prerelease \
    --title "Ferry $label for Android" --notes-file "$out/notes.md"
[ -n "${PUBLISH:-}" ] || set -- "$@" --draft
if [ -n "$dry" ]; then
    echo "DRY=1: everything passed. No tag was made and nothing was sent. It would run:"
    echo "    git tag $tag $short"
    echo "    gh release create $*"
    exit 0
fi
git tag "$tag" "$sha"
if ! url="$(gh release create "$@")"; then
    git tag -d "$tag" >/dev/null
    die "GitHub did not take the release. The tag was removed again."
fi
if [ -n "${PUBLISH:-}" ]; then echo "Published: $url"; else echo "A draft, which only you can see: $url"; fi
