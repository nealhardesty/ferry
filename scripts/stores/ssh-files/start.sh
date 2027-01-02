#!/bin/sh
# Starts the SSH server of a test container that has no SFTP. WITHOUT, in
# compose.yml, names programs this computer does not have.
set -eu

for program in ${WITHOUT:-}; do
    case "$program" in
    /*) rm -f "$program" ;;
    *) while found="$(command -v "$program")" && [ -n "$found" ] && [ -e "$found" ]; do rm -f "$found"; done ;;
    esac
done

# A new key for each container.
if command -v dropbear >/dev/null; then
    mkdir -p /etc/dropbear
    exec dropbear -F -E -R -p 22
fi
ssh-keygen -A >/dev/null
grep -v '^Subsystem' /etc/ssh/sshd_config >/etc/ssh/no_subsystem
exec /usr/sbin/sshd -D -e -f /etc/ssh/no_subsystem -o PasswordAuthentication=yes \
    -o PerSourcePenalties=no -o MaxStartups=100
