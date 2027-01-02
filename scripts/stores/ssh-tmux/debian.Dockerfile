# A Debian as people have it, but with tmux where Homebrew puts it: a command
# over SSH does not look there. LOCALE=no takes the UTF-8 locale away.
FROM debian:13-slim
RUN apt-get update -qq \
 && apt-get install -y -qq --no-install-recommends openssh-server procps tmux >/dev/null \
 && rm -rf /var/lib/apt/lists/* /etc/ssh/ssh_host_* \
 && mkdir -p /opt/homebrew/bin && mv /usr/bin/tmux /opt/homebrew/bin/tmux \
 && useradd -m -s /bin/bash ferry && echo 'ferry:ferry-test-secret' | chpasswd
COPY start.sh /start.sh
ENTRYPOINT ["/start.sh"]
