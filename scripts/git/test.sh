#!/usr/bin/env bash
# Runs ferry-git's tests against the server `make git-stores-up` started.
# Called by `make test-git`. A server that is not there fails the run.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
compose() { docker compose -p ferry-git-stores -f "$here/compose.yml" "$@"; }

if ! (exec 3<>/dev/tcp/127.0.0.1/19443) 2>/dev/null; then
    echo "test-git: no server at 127.0.0.1:19443. Run 'make git-stores-up' first." >&2
    exit 1
fi
# Made for this run, and never written down.
token="$(compose exec -T gitea gitea admin user generate-access-token \
    --username ferry --token-name "run-$(date +%s)-$$" \
    --scopes write:repository,write:user --raw | tr -d '\r\n')"
[ -n "$token" ] || { echo "test-git: Gitea made no token" >&2; exit 1; }

echo "==> git over HTTPS against Gitea"
FERRY_TEST_GIT_URL=https://127.0.0.1:19443 FERRY_TEST_GIT_USER=ferry \
    FERRY_TEST_GIT_TOKEN="$token" \
    exec cargo test --manifest-path "$root/core/Cargo.toml" --locked -p ferry-git \
    --test server -- --include-ignored
