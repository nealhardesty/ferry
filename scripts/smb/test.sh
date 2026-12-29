#!/usr/bin/env bash
# make test-smb: the SMB backend's integration tests against one server.
#
#   make test-smb                       the Samba containers (make stores-up)
#   FERRY_TEST_SMB_HOST=nas.local FERRY_TEST_SMB_SHARE=scratch \
#   FERRY_TEST_SMB_USER=me FERRY_TEST_SMB_PASSWORD=... make test-smb
#                                       a server of your own
#   scripts/smb/test.sh stable_ids      only the tests whose names match
#
# With FERRY_TEST_SMB_HOST set, nothing about the containers is assumed: the
# tests that need a read-only share, an encrypted share, a guest share or an
# SMB 2 server run only if their own variable is set, and say so loudly when
# it is not. core/crates/ferry-store/tests/smb.rs lists every variable.
#
# The tests work only inside folders they create, named ferry-test-<id>, in
# the share (under FERRY_TEST_SMB_ROOT if set), and remove them. A test that
# fails leaves its folder behind to be looked at.
#
# The password is read from the environment and is never written anywhere.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"

if [ -z "${FERRY_TEST_SMB_HOST:-}" ]; then
    eval "$("$root/scripts/stores/env.sh")"
    whose="the Samba containers"
    hint="Run 'make stores-up' first."
else
    if [ -z "${FERRY_TEST_SMB_SHARE:-}" ]; then
        echo "test-smb: FERRY_TEST_SMB_HOST is set but FERRY_TEST_SMB_SHARE is not. Name a share the tests may write to." >&2
        exit 1
    fi
    whose="your server"
    hint="Check the name, the port (FERRY_TEST_SMB_PORT, default 445) and that this machine can reach it."
fi
port="${FERRY_TEST_SMB_PORT:-445}"

# bash's own /dev/tcp: no nc needed.
if ! (exec 3<>"/dev/tcp/$FERRY_TEST_SMB_HOST/$port") 2>/dev/null; then
    echo "test-smb: $FERRY_TEST_SMB_HOST:$port is not answering. $hint" >&2
    exit 1
fi

echo "==> SMB integration tests against $whose: //$FERRY_TEST_SMB_HOST:$port/$FERRY_TEST_SMB_SHARE as ${FERRY_TEST_SMB_USER:-guest}"
for extra in READONLY_SHARE ENCRYPTED_SHARE GUEST_SHARE OLD_PORT AWAY_HOST; do
    name="FERRY_TEST_SMB_$extra"
    if [ -z "${!name:-}" ]; then
        echo "    $name is not set: the test that needs it will be SKIPPED"
    fi
done

# One test at a time, so that the timings printed mean something.
cargo test --manifest-path "$root/core/Cargo.toml" --locked -p ferry-store \
    --features smb --test smb -- --include-ignored --nocapture --test-threads=1 "$@"
# A sync knows a folder on a share by the ID the server gives it (SPEC §6.19).
echo "==> Folder identity on the share"
exec cargo test --manifest-path "$root/core/Cargo.toml" --locked -p ferry-engine \
    --test identity_smb -- --nocapture
