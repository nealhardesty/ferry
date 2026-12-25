#!/usr/bin/env bash
# make drive-login: signs a test Google account in for make test-drive.
#
# Opens the system browser on Google's sign-in page, waits on 127.0.0.1 for
# the answer, and keeps the refresh token in a file only you can read,
# outside the repository. Sign in with an account kept for testing, never
# one whose files matter.
set -euo pipefail

# shellcheck source=scripts/lib.sh
. "$(dirname "$0")/../lib.sh"
# shellcheck source=scripts/drive/env.sh
. "$ROOT/scripts/drive/env.sh"

drive_load_settings
drive_refuse_token_in_repo

if [ -z "$FERRY_TEST_GOOGLE_DESKTOP_CLIENT_ID" ]; then
    drive_explain_client
    die "drive-login: no Desktop-type client ID"
fi

say "Signing in to Google for the Drive tests"
cd "$ROOT/core"
exec cargo run -q -p ferry-store --features drive --locked --example drive_login
