#!/usr/bin/env bash
# make scripts-lint: the shell scripts and the CI workflows.
#
# Always: every script parses (bash -n) and is executable.
# With shellcheck installed: shellcheck. With actionlint installed: the
# workflows. A linter that is missing is named, never silently skipped.
set -euo pipefail
# shellcheck source=scripts/lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

cd "$ROOT"
failed=0

scripts="$(find scripts -type f \( -name '*.sh' -o -path 'scripts/hooks/*' \) | sort)"

say "Checking shell scripts"
for f in $scripts; do
    if ! bash -n "$f"; then failed=1; fi
    case "$f" in
    scripts/lib.sh) ;; # sourced, not run
    *) if [ ! -x "$f" ]; then
        echo "$f is not executable (chmod +x)" >&2
        failed=1
    fi ;;
    esac
done

if have shellcheck; then
    # shellcheck disable=SC2086  # a deliberate word list
    shellcheck -x $scripts || failed=1
else
    printf '%sSKIP%s shellcheck is not installed (make setup): scripts were checked for syntax only.\n' "$YELLOW" "$RESET"
fi

say "Checking CI workflows"
if have actionlint; then
    actionlint || failed=1
else
    printf '%sSKIP%s actionlint is not installed (make setup): workflows were not linted.\n' "$YELLOW" "$RESET"
fi

"$ROOT/scripts/secrets-check.sh" || failed=1

exit "$failed"
