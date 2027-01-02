# SSH servers for the SSH backend's tests (compose.yml has the options of
# each). The account and its password guard nothing. The shells are there
# because a path has to arrive whole in each of them. Alpine's csh.login ends
# in a bare "cd", which takes every shell home.
FROM alpine:3.22
RUN apk add --no-cache bash dash dropbear fish linux-pam mosh openssh-server-pam openssh-sftp-server tcsh zsh \
 && ln -sf /usr/sbin/sshd.pam /usr/sbin/sshd \
 && adduser -D -u 1000 -s /bin/bash ferry \
 && echo 'ferry:ferry-test-secret' | chpasswd \
 && for shell in zsh fish tcsh dash; do \
        adduser -D -s "$(command -v $shell)" "ferry-$shell" \
        && echo "ferry-$shell:ferry-test-secret" | chpasswd || exit 1; \
    done \
 && install -d -o ferry -g ferry /home/ferry/disks /home/ferry/disks/usb \
 && sed -i '/^cd$/d' /etc/csh.login \
 && rm -f /etc/ssh/ssh_host_*
COPY start.sh /start.sh
ENTRYPOINT ["/start.sh"]
