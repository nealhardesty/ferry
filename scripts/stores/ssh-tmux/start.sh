#!/bin/sh
# Starts the SSH server of this container, with a new key each time. Refused
# sign-ins do not shut the tests out. LOCALE=no: no locale with UTF-8 (Debian).
set -eu
[ "${LOCALE:-}" != no ] || rm -rf /usr/lib/locale/C.utf8
mkdir -p /run/sshd
ssh-keygen -A >/dev/null
exec /usr/sbin/sshd -D -e -o PasswordAuthentication=yes -o MaxStartups=100 "$@"
