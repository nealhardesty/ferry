#!/usr/bin/env bash
# CHANGELOG.md and release notes, written from commit messages by git-cliff.
#
#   changelog.sh write   rewrite CHANGELOG.md; commits since the last tag are
#                        filed under the version in VERSION
#   changelog.sh notes   print the notes for the version in VERSION, with no
#                        header: the text for the GitHub Release and for
#                        TestFlight's What to Test
set -euo pipefail
# shellcheck source=scripts/lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

have git-cliff || die "git-cliff is not installed. Run make setup."
cd "$ROOT"
tag="v$(ferry_version)"

case "${1:-write}" in
write)
    git-cliff --config cliff.toml --tag "$tag" --output CHANGELOG.md
    echo "Wrote CHANGELOG.md (unreleased commits filed under $tag)."
    ;;
notes)
    if git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
        # The tag exists: its notes are the commits between it and the tag before.
        git-cliff --config cliff.toml --strip all --tag-pattern 'v[0-9]*' -- "$(git describe --tags --abbrev=0 "$tag^" 2>/dev/null || git rev-list --max-parents=0 HEAD | tail -n 1)..$tag" 2>/dev/null ||
            git-cliff --config cliff.toml --strip all --latest
    else
        git-cliff --config cliff.toml --strip all --unreleased --tag "$tag"
    fi
    ;;
*) die "usage: changelog.sh write|notes" ;;
esac
