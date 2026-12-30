#!/usr/bin/env bash
# Prints the test stores' settings as shell exports:
#
#   eval "$(scripts/stores/env.sh)"
#
# The integration tests (make test-stores) read these names. They describe
# the containers in compose.yml and nothing else; the credentials are
# published on purpose and guard nothing.
set -euo pipefail

cat <<'EOF'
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
EOF
