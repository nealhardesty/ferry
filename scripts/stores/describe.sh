#!/usr/bin/env bash
# Prints where the test stores started by `make stores-up` are listening.
# The same values are exported as FERRY_TEST_* by scripts/stores/env.sh for
# the integration tests.
set -euo pipefail

cat <<'EOF'

Test stores are up (loopback only, throwaway credentials):

  S3      http://127.0.0.1:19000   bucket ferry-test   key ferry   secret ferry-test-secret   path-style
  WebDAV  http://127.0.0.1:18080   user ferry          password ferry-test-secret
  SMB     127.0.0.1:11445          share ferry         user ferry  password ferry-test-secret
                                   also ferry-ro (read-only), ferry-enc (encrypted), ferry-guest (guests),
                                   ferry-locked (listed, and closed to this account)
  SMB 2   127.0.0.1:11446          share ferry         the same folder from a server held to SMB 2.1
  SMB     127.0.0.1:11447          share ferry         a server that opens its share and cannot list it
  SSH     127.0.0.1:11022          user ferry          password ferry-test-secret
                                   11023 without OpenSSH's additions to SFTP, 11024 files only,
                                   11025 a disk of 8 MB, 11026 asks for the password in its own words,
                                   11027 Dropbear in place of OpenSSH, 11028 a terminal and no files
                                   Without SFTP: 11050 OpenSSH with its file server not offered,
                                   11051 OpenSSH and GNU's commands, 11052 Dropbear, BusyBox and scp,
                                   11053 the same without scp, stat and cksum
                                   11041 a tmux of each age (users t23 to t36), 11042 Debian with tmux
                                   where Homebrew puts it, 11043 the same without a UTF-8 locale

  eval "$(scripts/stores/env.sh)"   exports these as FERRY_TEST_* variables
  make stores-down                  stops them and deletes their data
EOF
