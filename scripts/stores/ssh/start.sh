#!/bin/sh
# Starts the SSH server of a test container. What is given to the container
# as its command goes to the server. Settings, all in compose.yml:
#
#   SERVER=dropbear   Dropbear in place of OpenSSH, with OpenSSH's file server
#                     beside it, as Raspberry Pi systems and OpenWrt have it
#   SFTP=no           Dropbear without a file server
#   MOSH=no           no mosh-server
#   MOSH=60021:60040  mosh-server takes its UDP port from these
set -eu

real=/usr/bin/mosh-server
case "${MOSH:-}" in
"") ;;
no) rm -f "$real" ;;
*)
    [ -e "$real.real" ] || mv "$real" "$real.real"
    printf '#!/bin/sh\nshift\nexec %s.real new -p %s "$@"\n' "$real" "$MOSH" >"$real"
    chmod 755 "$real"
    ;;
esac

[ "${SFTP:-}" != no ] || rm -f /usr/lib/ssh/sftp-server

# A new key for each container. In both cases refused sign-ins do not shut the
# tests out: they get passwords wrong on purpose.
if [ "${SERVER:-}" = dropbear ]; then
    mkdir -p /etc/dropbear
    exec dropbear -F -E -R -p 22 "$@"
fi
ssh-keygen -A >/dev/null
exec /usr/sbin/sshd -D -e -o PasswordAuthentication=yes -o PerSourcePenalties=no \
    -o MaxStartups=100 -o MaxSessions=50 "$@"
