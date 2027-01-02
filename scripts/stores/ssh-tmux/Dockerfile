# One computer on which each account has another tmux, for what Ferry does
# with sessions that last (SPEC §8.12). Every tmux is the one a release of
# Alpine came with, and runs with that release's own libraries, unchanged.
# The accounts and their password guard nothing.
FROM alpine:3.22
RUN apk add --no-cache bash fish less mosh ncurses-terminfo openssh-server tcsh tmux vim zsh \
 && mkdir /tmux && mv /usr/bin/tmux /tmux/3.5 \
 && for one in t23:3.5 t26:3.7 t29:3.10 t30:3.11 t31:3.13 t32:3.15 t33:3.17 t34:3.20 t36:3.23; do \
        root=/tmux/${one%:*}; mkdir -p "$root/etc/apk" \
        && cp -r "/usr/share/apk/keys/$(apk --print-arch)" "$root/etc/apk/keys" \
        && apk add -q --no-cache --no-scripts --root "$root" --initdb --keys-dir /etc/apk/keys \
            --repository "https://dl-cdn.alpinelinux.org/alpine/v${one#*:}/main" tmux || exit 1; \
    done
COPY tmux.sh accounts.sh start.sh /tmux/
RUN sh /tmux/accounts.sh
ENTRYPOINT ["/tmux/start.sh"]
