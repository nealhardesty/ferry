# The unchanged mosh-server the ignored tests of ferry-mosh talk to.
FROM alpine:3.22
RUN apk add --no-cache mosh-server tmux bash less vim ncurses \
 && adduser -D -s /bin/bash ferry \
 && printf 'set -g status off\nset -g escape-time 0\nset -g default-terminal tmux-256color\nset -as terminal-features ",xterm*:RGB"\n' > /home/ferry/.tmux.conf
USER ferry
WORKDIR /home/ferry
ENV LANG=C.UTF-8 LC_ALL=C.UTF-8 SHELL=/bin/bash PS1='$ '
CMD ["sleep", "1800"]
