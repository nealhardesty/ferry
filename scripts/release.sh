#!/usr/bin/env bash
# A release is a tag (ARCHITECTURE §12). Nothing is built or published from
# a laptop: this script only tags, and CI does the rest from the tag.
#
#   release.sh tag      check everything, tag HEAD as v<VERSION>, push the tag
#   release.sh github   create the GitHub Release for v<VERSION>; run by CI
#
# DRY_RUN=1 makes `tag` do every check and stop before tagging.
set -euo pipefail
# shellcheck source=scripts/lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

cd "$ROOT"
version="$(ferry_version)"
tag="v$version"

default_branch() {
    git symbolic-ref -q --short refs/remotes/origin/HEAD 2>/dev/null | sed 's|^origin/||' || true
}

cmd_tag() {
    local branch main
    "$ROOT/scripts/version.sh" check

    main="$(default_branch)"
    main="${main:-master}"
    branch="$(git rev-parse --abbrev-ref HEAD)"
    [ "$branch" = "$main" ] || die "releases are tagged on $main, and this is $branch."

    [ -z "$(git status --porcelain)" ] || die "the working tree is not clean. Commit or discard changes first."

    git rev-parse -q --verify "refs/tags/$tag" >/dev/null && die "$tag already exists. Bump the version first (make bump-patch, bump-minor, bump-major or bump-pre)."

    grep -q "^## \[$version\]" CHANGELOG.md || die "CHANGELOG.md has no entry for $version. Run a bump target, which writes it."

    git fetch -q origin "$main"
    [ "$(git rev-parse HEAD)" = "$(git rev-parse "origin/$main")" ] || die "$main differs from origin/$main. Push or pull first, so the tag names a commit that is on the remote."

    "$ROOT/scripts/secrets-check.sh"
    make -C "$ROOT" check

    if [ -n "${DRY_RUN:-}" ]; then
        echo "DRY_RUN is set: every check passed; $tag was not created."
        return
    fi
    git tag -a "$tag" -m "Ferry $version"
    git push origin "$tag"
    echo "Pushed $tag. CI builds, signs and publishes from it."
}

cmd_github() {
    have gh || die "the GitHub CLI (gh) is not installed."
    git rev-parse -q --verify "refs/tags/$tag" >/dev/null || die "$tag does not exist. make release creates it."

    local notes assets=() flags=()
    notes="$(mktemp)"
    "$ROOT/scripts/changelog.sh" notes >"$notes"

    # A version with a label is marked as a pre-release.
    case "$version" in *-*) flags+=(--prerelease) ;; esac

    # Phase 4 onwards: the APK and its checksum. Before that, notes only.
    for f in "dist/ferry-$version.apk" "dist/ferry-$version.apk.sha256"; do
        [ -f "$f" ] && assets+=("$f")
    done
    # The command-line tool: all of it or nothing, as the install script and
    # the formula name every package. The checksums are written last.
    if [ -f dist/cli/ferry-checksums.txt ]; then
        for f in macos-arm64 macos-x86_64 linux-arm64 linux-x86_64; do
            f="dist/cli/ferry-$f.tar.gz"
            [ -f "$f" ] || die "$f is missing. make cli-package makes it."
            assets+=("$f")
        done
        (cd dist/cli && shasum -a 256 -c ferry-checksums.txt) || die "the packages are not those of their checksums. Run make cli-package-sums."
        grep -q "version \"$version\"" dist/cli/ferry.rb || die "dist/cli is not of version $version. Run make cli-package."
        assets+=(dist/cli/ferry-checksums.txt dist/cli/install.sh dist/cli/ferry.rb)
    fi
    if [ "${#assets[@]}" -eq 0 ]; then
        note "No release assets in dist/: this release carries source and notes only."
    fi

    gh release create "$tag" --verify-tag --title "Ferry $version" --notes-file "$notes" \
        ${flags[@]+"${flags[@]}"} ${assets[@]+"${assets[@]}"}
    rm -f "$notes"
}

case "${1:-}" in
tag) cmd_tag ;;
github) cmd_github ;;
*) die "usage: release.sh tag|github" ;;
esac
