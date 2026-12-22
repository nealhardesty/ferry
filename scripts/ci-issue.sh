#!/usr/bin/env bash
# make ci-report-failure: tells a person that a scheduled run failed.
#
# Opens a GitHub issue, or adds a comment to the open issue with the same
# title, so a failure that repeats every night makes one issue and not
# thirty. Run by CI; needs the GitHub CLI and a token in GH_TOKEN.
#
#   ci-issue.sh "<title>" "<detail>"
set -euo pipefail
# shellcheck source=scripts/lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

title="${1:-}" detail="${2:-}"
[ -n "$title" ] || die "usage: ci-issue.sh <title> <detail>"
have gh || die "the GitHub CLI (gh) is not installed."

run_url="${GITHUB_SERVER_URL:-https://github.com}/${GITHUB_REPOSITORY:-}/actions/runs/${GITHUB_RUN_ID:-}"
body="$(printf '%s\n\nRun: %s\nCommit: %s\nVersion: %s\n' "$detail" "$run_url" "${GITHUB_SHA:-unknown}" "$(ferry_version)")"

existing="$(gh issue list --state open --search "in:title \"$title\"" --json number,title \
    --jq ".[] | select(.title == \"$title\") | .number" | head -n 1)"

if [ -n "$existing" ]; then
    gh issue comment "$existing" --body "$body"
    echo "Commented on issue #$existing."
else
    gh issue create --title "$title" --body "$body"
fi
