# OpenSSH for the SSH backend's tests (compose.yml has the options of each
# server). The account and its password guard nothing. The shells are there
# because a path has to arrive whole in each of them.
FROM alpine:3.22
RUN apk add --no-cache bash dash fish linux-pam mosh openssh-server-pam openssh-sftp-server tcsh zsh \
 && ln -sf /usr/sbin/sshd.pam /usr/sbin/sshd \
 && adduser -D -u 1000 -s /bin/bash ferry \
 && echo 'ferry:ferry-test-secret' | chpasswd \
 && for shell in zsh fish tcsh dash; do \
        adduser -D -s "$(command -v $shell)" "ferry-$shell" \
        && echo "ferry-$shell:ferry-test-secret" | chpasswd || exit 1; \
    done \
 && rm -f /etc/ssh/ssh_host_*
# A new host key for each container. Penalties are off: the tests get
# passwords wrong on purpose, and would lock one another out.
ENTRYPOINT ["/bin/sh", "-c", "ssh-keygen -A >/dev/null && exec /usr/sbin/sshd -D -e -o PasswordAuthentication=yes -o PerSourcePenalties=no -o MaxStartups=100 -o MaxSessions=50 \"$@\"", "sshd"]
