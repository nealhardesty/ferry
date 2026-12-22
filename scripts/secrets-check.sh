#!/usr/bin/env bash
# make secrets-check: refuses files that must never be in git (SPEC §25).
#
# The one fixed rule of the project is that nothing secret is in the
# repository, which is public. This looks at what git tracks and at what is
# staged, by name and by a few unmistakable contents. It is a seat belt, not
# a scanner: it catches the accidents this project can actually have.
set -euo pipefail
# shellcheck source=scripts/lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

cd "$ROOT"
bad=0

files="$( (
    git ls-files
    git diff --cached --name-only --diff-filter=ACMR
) | sort -u)"

# By name: signing material and local settings.
while IFS= read -r f; do
    [ -n "$f" ] || continue
    case "$f" in
    *.example | *.sample) continue ;;
    esac
    case "$f" in
    *.jks | *.keystore | *.p12 | *.pfx | *.mobileprovision | *.provisionprofile | *.p8 | \
        *.cer | *.pem | *.key | */Signing.xcconfig | Signing.xcconfig | \
        */keystore.properties | keystore.properties | */local.properties | local.properties | \
        .env | */.env | *.env.local | */google-services.json | */GoogleService-Info.plist | \
        */client_secret*.json | client_secret*.json)
        case "$f" in
        # Test certificates and vault fixtures are published on purpose.
        core/fixtures/*) continue ;;
        scripts/toolchain.env) continue ;;
        esac
        echo "must not be committed: $f" >&2
        bad=1
        ;;
    esac
done <<EOF
$files
EOF

# By content: private keys and Google or GitHub credentials.
pattern='-----BEGIN ([A-Z ]+ )?PRIVATE KEY-----|[0-9]+-[0-9a-z]{32}\.apps\.googleusercontent\.com|gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{60,}|AKIA[0-9A-Z]{16}'
while IFS= read -r f; do
    [ -n "$f" ] && [ -f "$f" ] || continue
    case "$f" in
    core/fixtures/* | scripts/secrets-check.sh) continue ;;
    esac
    if grep -IEq -e "$pattern" "$f" 2>/dev/null; then
        echo "looks like a credential or private key: $f" >&2
        bad=1
    fi
done <<EOF
$files
EOF

if [ "$bad" -ne 0 ]; then
    echo "ferry: nothing secret belongs in this repository (SPEC §25)." >&2
    exit 1
fi
echo "No secrets or signing material among the tracked and staged files."
