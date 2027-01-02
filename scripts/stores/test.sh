#!/usr/bin/env bash
# Runs the integration tests of every backend that has them against the
# local test stores (make stores-up). Called by `make test-stores`.
#
#   scripts/stores/test.sh            every backend
#   scripts/stores/test.sh s3 webdav  only these
#
# A backend takes part when ferry-store has a cargo feature of its name and
# a test file core/crates/ferry-store/tests/<name>.rs. Those tests are
# ignored in a plain `cargo test`; here they are run, and a server that is
# not answering fails the run, naming itself, before any test starts.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
crate="$root/core/crates/ferry-store"

eval "$("$here/env.sh")"

wanted="${*:-s3 webdav smb ssh}"
features=""
tests=""
for backend in $wanted; do
    if [ ! -f "$crate/tests/$backend.rs" ]; then
        echo "test-stores: no tests for $backend yet ($crate/tests/$backend.rs is absent); skipping it" >&2
        continue
    fi
    if ! grep -q "^$backend = \[" "$crate/Cargo.toml"; then
        echo "test-stores: ferry-store has no '$backend' feature yet; skipping it" >&2
        continue
    fi
    features="${features:+$features,}$backend"
    tests="$tests --test $backend"
done
if [ -z "$features" ]; then
    echo "test-stores: no backend has integration tests yet" >&2
    exit 1
fi

# Fail early and plainly if a server is not there.
reachable() {
    # bash's own /dev/tcp: no curl or nc needed.
    (exec 3<>"/dev/tcp/$1/$2") 2>/dev/null
}
host_port() {
    local rest="${1#*://}"
    rest="${rest%%/*}"
    echo "${rest%%:*} ${rest##*:}"
}
missing=""
case ",$features," in *,s3,*)
    # shellcheck disable=SC2046
    reachable $(host_port "$FERRY_TEST_S3_ENDPOINT") || missing="$missing S3($FERRY_TEST_S3_ENDPOINT)" ;;
esac
case ",$features," in *,webdav,*)
    # shellcheck disable=SC2046
    reachable $(host_port "$FERRY_TEST_WEBDAV_URL") || missing="$missing WebDAV($FERRY_TEST_WEBDAV_URL)" ;;
esac
case ",$features," in *,smb,*)
    reachable "$FERRY_TEST_SMB_HOST" "$FERRY_TEST_SMB_PORT" || missing="$missing SMB($FERRY_TEST_SMB_HOST:$FERRY_TEST_SMB_PORT)" ;;
esac
case ",$features," in *,ssh,*)
    for port in "$FERRY_TEST_SSH_PORT" "$FERRY_TEST_SSH_PLAIN_PORT" "$FERRY_TEST_SSH_FILES_PORT" \
        "$FERRY_TEST_SSH_FULL_PORT" "$FERRY_TEST_SSH_ASK_PORT" "$FERRY_TEST_SSH_DROPBEAR_PORT" "$FERRY_TEST_SSH_NOFILES_PORT" \
        "$FERRY_TEST_SSH_TMUX_PORT" "$FERRY_TEST_SSH_TMUX_DEBIAN_PORT" "$FERRY_TEST_SSH_TMUX_NO_UTF8_PORT"; do
        reachable "$FERRY_TEST_SSH_HOST" "$port" || missing="$missing SSH($FERRY_TEST_SSH_HOST:$port)"
    done ;;
esac
if [ -n "$missing" ]; then
    echo "test-stores: not answering:$missing. Run 'make stores-up' first." >&2
    exit 1
fi

echo "==> Store integration tests: $features"
# One test at a time: the tests of one backend share a server, and rclone's
# servers fail requests that create the same folder at the same moment.
# shellcheck disable=SC2086
cargo test --manifest-path "$root/core/Cargo.toml" --locked -p ferry-store \
    --features "$features" $tests -- --include-ignored --test-threads=1

# What only shows above the store: a sync with a computer over SSH, and the
# connection test, the key and the terminal as the apps call them.
case ",$features," in *,ssh,*)
    echo "==> A sync, and the boundary, against the SSH servers"
    cargo test --manifest-path "$root/core/Cargo.toml" --locked -p ferry-engine \
        --test sync_ssh -- --nocapture
    cargo test --manifest-path "$root/core/Cargo.toml" --locked -p ferry-ffi \
        --lib ssh::live -- --nocapture --test-threads=1
    echo "==> Sessions that last, in every tmux"
    cargo test --manifest-path "$root/core/Cargo.toml" --locked -p ferry-ffi \
        --lib ssh::lasting -- --nocapture --test-threads=1
    # All of it again with Dropbear where OpenSSH was.
    echo "==> The same against Dropbear"
    export FERRY_TEST_SSH_PORT="$FERRY_TEST_SSH_DROPBEAR_PORT"
    cargo test --manifest-path "$root/core/Cargo.toml" --locked -p ferry-store \
        --features "$features" --test ssh -- --include-ignored --test-threads=1
    cargo test --manifest-path "$root/core/Cargo.toml" --locked -p ferry-ffi \
        --lib ssh::live -- --nocapture --test-threads=1 ;;
esac
