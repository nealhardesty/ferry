#!/usr/bin/env bash
# Finds what the Google Drive tests need, for test.sh and login.sh. Source
# it after scripts/lib.sh; do not run it.
#
# Everything it reads lives outside the repository (SPEC §25), and nothing
# it reads is ever printed:
#
#   FERRY_TEST_GOOGLE_DESKTOP_CLIENT_ID      a Desktop-type OAuth client ID
#   FERRY_TEST_GOOGLE_DESKTOP_CLIENT_SECRET  that client's secret, if Google
#                                            asks for one (optional)
#   FERRY_TEST_GOOGLE_REFRESH_TOKEN          or the file below
#   FERRY_TEST_GOOGLE_TOKEN_FILE             where `make drive-login` keeps
#                                            the refresh token
#                                            (~/.config/ferry/test-drive.token)
#
# Names not already in the environment are looked up in
# ~/.config/ferry/dev.env (or the file FERRY_DEV_ENV names). That file is
# read as lines of NAME=value, never executed.
#
# docs/guides/google-client-id.md says how to make the client.

FERRY_DEV_ENV="${FERRY_DEV_ENV:-$HOME/.config/ferry/dev.env}"

# drive_setting NAME: the value of NAME from the environment, or else from
# the settings file; empty when neither has it.
drive_setting() {
    local name="$1" value=""
    eval "value=\"\${$name:-}\""
    if [ -z "$value" ] && [ -f "$FERRY_DEV_ENV" ]; then
        value="$(sed -n "s/^[[:space:]]*\(export[[:space:]][[:space:]]*\)\{0,1\}$name=//p" "$FERRY_DEV_ENV" | tail -n 1)"
        # Strip one pair of surrounding quotes and any trailing space.
        value="$(printf '%s' "$value" | sed -e 's/[[:space:]]*$//' -e 's/^"\(.*\)"$/\1/' -e "s/^'\(.*\)'\$/\1/")"
    fi
    printf '%s' "$value"
}

drive_load_settings() {
    FERRY_TEST_GOOGLE_DESKTOP_CLIENT_ID="$(drive_setting FERRY_TEST_GOOGLE_DESKTOP_CLIENT_ID)"
    FERRY_TEST_GOOGLE_DESKTOP_CLIENT_SECRET="$(drive_setting FERRY_TEST_GOOGLE_DESKTOP_CLIENT_SECRET)"
    FERRY_TEST_GOOGLE_TOKEN_FILE="$(drive_setting FERRY_TEST_GOOGLE_TOKEN_FILE)"
    FERRY_TEST_GOOGLE_TOKEN_FILE="${FERRY_TEST_GOOGLE_TOKEN_FILE:-$HOME/.config/ferry/test-drive.token}"
    FERRY_TEST_GOOGLE_REFRESH_TOKEN="$(drive_setting FERRY_TEST_GOOGLE_REFRESH_TOKEN)"
    if [ -z "$FERRY_TEST_GOOGLE_REFRESH_TOKEN" ] && [ -f "$FERRY_TEST_GOOGLE_TOKEN_FILE" ]; then
        FERRY_TEST_GOOGLE_REFRESH_TOKEN="$(tr -d ' \n\r' <"$FERRY_TEST_GOOGLE_TOKEN_FILE")"
    fi
    DRIVE_HAS_IOS_CLIENT=""
    if [ -n "$(drive_setting FERRY_TEST_GOOGLE_CLIENT_ID)" ]; then
        DRIVE_HAS_IOS_CLIENT=1
    fi
    export FERRY_TEST_GOOGLE_DESKTOP_CLIENT_ID FERRY_TEST_GOOGLE_DESKTOP_CLIENT_SECRET
    export FERRY_TEST_GOOGLE_TOKEN_FILE FERRY_TEST_GOOGLE_REFRESH_TOKEN
}

# Says what a Desktop client is for, when it is the thing missing.
drive_explain_client() {
    note "FERRY_TEST_GOOGLE_DESKTOP_CLIENT_ID is not set (looked in the environment"
    note "and in $FERRY_DEV_ENV)."
    if [ -n "$DRIVE_HAS_IOS_CLIENT" ]; then
        note "FERRY_TEST_GOOGLE_CLIENT_ID is set, but it is the app's iOS-type client:"
        note "Google lets only a Desktop-type client sign in from a terminal."
    fi
    note "Make a Desktop-type client in the same Google Cloud project (five minutes):"
    note "docs/guides/google-client-id.md, \"A client for the command line\"."
}

# Fails if the working folder is inside the repository's tracked tree in a
# way that would put the token file there.
drive_refuse_token_in_repo() {
    case "$FERRY_TEST_GOOGLE_TOKEN_FILE" in
        "$ROOT"/*) die "FERRY_TEST_GOOGLE_TOKEN_FILE points inside the repository; a token never goes there (SPEC §25)" ;;
    esac
}
