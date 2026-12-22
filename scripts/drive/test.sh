#!/usr/bin/env bash
# make test-drive: the Google Drive backend against Google itself, by hand.
#
# It needs a Google account kept for testing, a Desktop-type OAuth client
# and a sign-in (make drive-login). With any of those missing it tests
# nothing, says so loudly, and names what is missing.
#
# The test works only inside one folder it creates in that account's My
# Drive, named ferry-test-drive-<time>, and moves that folder to Drive's
# trash when it finishes. It touches nothing else.
set -euo pipefail

# shellcheck source=scripts/lib.sh
. "$(dirname "$0")/../lib.sh"
# shellcheck source=scripts/drive/env.sh
. "$ROOT/scripts/drive/env.sh"

drive_load_settings
drive_refuse_token_in_repo

skipped() {
    printf '\n%s%s' "$YELLOW" "$BOLD"
    printf '  ##############################################################\n'
    printf '  #  test-drive: SKIPPED. Nothing was tested against Google.   #\n'
    printf '  ##############################################################%s\n\n' "$RESET"
}

if [ -z "$FERRY_TEST_GOOGLE_DESKTOP_CLIENT_ID" ]; then
    skipped
    drive_explain_client
    exit 0
fi
if [ -z "$FERRY_TEST_GOOGLE_REFRESH_TOKEN" ]; then
    skipped
    note "There is no sign-in: FERRY_TEST_GOOGLE_REFRESH_TOKEN is not set and"
    note "$FERRY_TEST_GOOGLE_TOKEN_FILE does not exist."
    note "Run: make drive-login   (it opens a browser; sign in with the TEST account)"
    exit 0
fi

say "Testing the Drive backend against Google"
note "Only the folder ferry-test-drive-<time> in the signed-in account's My Drive is"
note "touched; it is moved to Drive's trash afterwards."

cd "$ROOT/core"
exec cargo test -p ferry-store --features drive --locked --test drive -- \
    --ignored --nocapture --test-threads=1 live::
