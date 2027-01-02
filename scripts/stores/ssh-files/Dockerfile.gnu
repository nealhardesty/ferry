# A Debian computer whose SSH server offers no SFTP (compose.yml, start.sh).
# The accounts and their password guard nothing; each has another shell to
# sign in with.
FROM debian:13-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends openssh-server openssh-client openssh-sftp-server netcat-openbsd \
      zsh fish tcsh dash \
 && rm -rf /var/lib/apt/lists/* /etc/ssh/ssh_host_* \
 && useradd -m -u 1000 -s /bin/bash ferry \
 && echo 'ferry:ferry-test-secret' | chpasswd \
 && for shell in zsh fish tcsh dash; do \
        useradd -m -s "$(command -v $shell)" "ferry-$shell" \
        && echo "ferry-$shell:ferry-test-secret" | chpasswd || exit 1; \
    done \
 && install -d -o ferry -g ferry /home/ferry/disks /home/ferry/disks/usb /home/ferry/disks/small /home/ferry/disks/fixed \
 && mkdir -p /run/sshd
COPY start.sh /start.sh
ENTRYPOINT ["/start.sh"]
