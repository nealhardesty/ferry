#!/usr/bin/env bash
# Says, plainly, that a target is not built yet and when it arrives.
#
#   pending.sh fail <target> <phase> <what>   exits 2
#   pending.sh skip <target> <phase> <what>   exits 0; used by aggregates
#
# A target that cannot work yet never pretends to succeed, and an aggregate
# never skips a part without naming it (AGENTS.md: report honestly).
set -euo pipefail

mode="$1" target="$2" phase="$3" what="$4"

case "$mode" in
fail)
    {
        printf "ferry: 'make %s' is not built yet.\n" "$target"
        printf '       It will run %s.\n' "$what"
        printf '       Arrives in phase %s. See ROADMAP.md.\n' "$phase"
    } >&2
    exit 2
    ;;
skip)
    printf '\033[33mSKIP\033[0m %s: %s. Arrives in phase %s.\n' "$target" "$what" "$phase"
    ;;
*)
    echo "pending.sh: unknown mode '$mode'" >&2
    exit 64
    ;;
esac
