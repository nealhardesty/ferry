#!/usr/bin/env bash
# Prints the test stores' settings as shell exports:
#
#   eval "$(scripts/stores/env.sh)"
#
# The integration tests (make test-stores) read these names. They describe
# the containers in compose.yml and nothing else; the credentials are
# published on purpose and guard nothing.
set -euo pipefail

cat <<EOF
export FERRY_TEST_S3_ENDPOINT=http://127.0.0.1:19000
export FERRY_TEST_S3_REGION=us-east-1
export FERRY_TEST_S3_BUCKET=ferry-test
export FERRY_TEST_S3_ACCESS_KEY=ferry
export FERRY_TEST_S3_SECRET_KEY=ferry-test-secret
export FERRY_TEST_WEBDAV_URL=http://127.0.0.1:18080
export FERRY_TEST_WEBDAV_USER=ferry
export FERRY_TEST_WEBDAV_PASSWORD=ferry-test-secret
export FERRY_TEST_SMB_HOST=127.0.0.1
export FERRY_TEST_SMB_PORT=11445
export FERRY_TEST_SMB_SHARE=ferry
export FERRY_TEST_SMB_USER=ferry
export FERRY_TEST_SMB_PASSWORD=ferry-test-secret
export FERRY_TEST_SMB_READONLY_SHARE=ferry-ro
export FERRY_TEST_SMB_ENCRYPTED_SHARE=ferry-enc
export FERRY_TEST_SMB_GUEST_SHARE=ferry-guest
export FERRY_TEST_SMB_LOCKED_SHARE=ferry-locked
export FERRY_TEST_SMB_OLD_PORT=11446
export FERRY_TEST_SMB_NOLIST_PORT=11447
export FERRY_TEST_SSH_HOST=127.0.0.1
export FERRY_TEST_SSH_PORT=11022
export FERRY_TEST_SSH_USER=ferry
export FERRY_TEST_SSH_PASSWORD=ferry-test-secret
export FERRY_TEST_SSH_PLAIN_PORT=11023
export FERRY_TEST_SSH_FILES_PORT=11024
export FERRY_TEST_SSH_FULL_PORT=11025
export FERRY_TEST_SSH_ASK_PORT=11026
export FERRY_TEST_SSH_DROPBEAR_PORT=11027
export FERRY_TEST_SSH_NOFILES_PORT=${FERRY_TEST_SSH_NOFILES_PORT:-11028}
export FERRY_TEST_SSH_PROGRAM_PORT=11050
export FERRY_TEST_SSH_GNU_PORT=11051
export FERRY_TEST_SSH_BUSYBOX_PORT=11052
export FERRY_TEST_SSH_BARE_PORT=11053
export FERRY_TEST_SSH_TMUX_PORT=11041
export FERRY_TEST_SSH_TMUX_DEBIAN_PORT=11042
export FERRY_TEST_SSH_TMUX_NO_UTF8_PORT=11043
EOF
