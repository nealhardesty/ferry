#!/bin/sh
# The tmux of the account that asks: ~/.tmux-is names it. An old one cannot
# read the terminal descriptions of a new system, so it has its own.
is=$(cat "$HOME/.tmux-is" 2>/dev/null || echo 3.5)
[ "$is" != 3.5 ] || exec /tmux/3.5 "$@"
there=/tmux/$is
if [ -e "$there/usr/share/terminfo/x/xterm-256color" ]; then
    export TERMINFO="$there/usr/share/terminfo"
fi
exec "$there"/lib/ld-musl-*.so.1 --library-path "$there/lib:$there/usr/lib" "$there/usr/bin/tmux" "$@"
