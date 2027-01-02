#!/bin/sh
# Makes the accounts of the container, one for each thing that differs.
set -eu

account() { # name, shell
    adduser -D -s "$(command -v "$2")" "$1"
    echo "$1:ferry-test-secret" | chpasswd
}
owned() { chown -R "$1:$1" "/home/$1"; }

install -m 755 /tmux/tmux.sh /usr/bin/tmux

# A tmux of each age: t23 has 2.3, and so on; t35 the one of this system.
for is in t23 t26 t29 t30 t31 t32 t33 t34 t35 t36; do
    account "$is" bash
    [ "$is" = t35 ] || echo "$is" >"/home/$is/.tmux-is"
    owned "$is"
done

# Shells that are no Bourne shell.
account fish fish
account tcsh tcsh
sed -i '/^cd$/d' /etc/csh.login

# Start-up files that start tmux by themselves: with the usual question
# whether somebody is there, and without it.
account starts bash
cat >/home/starts/.bashrc <<'END'
case $- in *i*) [ -n "${TMUX:-}" ] || exec tmux new-session -A -s mine ;; esac
END
echo '. ~/.bashrc' >/home/starts/.bash_profile
owned starts
account always bash
cat >/home/always/.bashrc <<'END'
[ -n "${TMUX:-}" ] || exec tmux new-session -A -s mine
END
echo '. ~/.bashrc' >/home/always/.bash_profile
owned always

# A start-up file that talks, as many do.
account talks bash
echo 'echo "Welcome, and mind the step."' >/home/talks/.bashrc
owned talks

# Settings of one's own: no session outlives its last window, the mouse on,
# another prefix, numbers from one.
account own bash
cat >/home/own/.tmux.conf <<'END'
set -g mouse on
set -g prefix C-a
set -g base-index 1
set -g status off
END
owned own
account unkept bash
echo 'set -g destroy-unattached on' >/home/unkept/.tmux.conf
owned unkept
