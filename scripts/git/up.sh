#!/usr/bin/env bash
# Starts the git test server and waits until its user can sign in. Called by
# `make git-stores-up`.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
compose() { docker compose -p ferry-git-stores -f "$here/compose.yml" "$@"; }

compose up -d
tries=0
until compose exec -T gitea gitea admin user list >/dev/null 2>&1; do
    tries=$((tries + 1))
    if [ "$tries" -ge 60 ]; then
        compose logs --tail 30 gitea >&2
        echo "git-stores: Gitea did not start" >&2
        exit 1
    fi
    sleep 2
done
# Read whole first: grep -q leaves early, and pipefail would call that a failure.
users="$(compose exec -T gitea gitea admin user list)"
if ! grep -qw ferry <<<"$users"; then
    compose exec -T gitea gitea admin user create --username ferry \
        --password ferry-test-secret --email ferry@example.invalid \
        --must-change-password=false >/dev/null
fi
echo "Gitea answers at https://127.0.0.1:19443 (its own certificate; user ferry). Next: make test-git"
