#!/usr/bin/env bash
# Tries what package.sh made, as a person would get it: from a web server,
# with the install script or Homebrew, on systems that have nothing of ours.
#
#   try.sh packages   the Mac's here, in a temporary folder; Linux's in
#                     containers, the other processor's emulated
#   try.sh formula    Homebrew, in its own container
#
# Nothing is installed on this machine, and nothing is taken from GitHub.
set -euo pipefail
# shellcheck source=scripts/lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"

here="$ROOT/scripts/cli"
out="$ROOT/dist/cli"
version="$(ferry_version)"
[ -f "$out/ferry-checksums.txt" ] || die "there is nothing to try. Run make cli-package."
(cd "$out" && shasum -a 256 -c ferry-checksums.txt >/dev/null) || die "the checksums are not those of the packages."
have docker || die "the packages are tried in containers, and there is no Docker here."

work="$(mktemp -d "${TMPDIR:-/tmp}/ferry-try.XXXXXX")"
web=""
trap '[ -z "$web" ] || { kill "$web" && wait "$web"; } 2>/dev/null || true; rm -rf "$work"' EXIT

# The release page's stand-in. Containers reach it as host.docker.internal.
bind=127.0.0.1
[ "$(uname -s)" = Darwin ] || bind=0.0.0.0
python3 -u -m http.server 0 --bind "$bind" --directory "$out" >"$work/web" 2>&1 &
web=$!
port=""
for _ in 1 2 3 4 5 6 7 8 9 10; do
    port="$(sed -n 's/.* port \([0-9]*\).*/\1/p' "$work/web" | head -n 1)"
    [ -z "$port" ] || break
    sleep 1
done
[ -n "$port" ] || die "no web server for the packages: $(cat "$work/web")"

in_container() { # in_container PLATFORM IMAGE SCRIPT
    docker run --rm -i --platform "$1" --add-host host.docker.internal:host-gateway \
        -v "$out:/dist:ro" -v "$here:/scripts:ro" -e "FERRY_DOWNLOADS=http://host.docker.internal:$port" \
        -e "VERSION=$version" -e "STORES_HOST=${STORES:+host.docker.internal}" "$2" sh -eu -c "$3"
}

# The same for each system: install, install again over a daemon that runs,
# a download that is not whole, remove.
# shellcheck disable=SC2016  # for the shell that runs it
walk='
    sh "$script" >"$tmp/said" || { cat "$tmp/said"; exit 1; }
    ferry="$HOME/.local/bin/ferry"
    grep -q "^Installed ferry $VERSION" "$tmp/said"
    grep -q "not in your PATH" "$tmp/said"
    [ "$(ls -A "$HOME")" = .local ] && [ "$(ls -A "$HOME/.local/bin")" = ferry ]
    export FERRY_DATA_DIR="$tmp/data" FERRY_CONFIG="$tmp/ferry.toml" FERRY_SECRETS=file
    "$ferry" daemon start >/dev/null
    was="$("$ferry" daemon status --json | tr -d " \n" | sed "s/.*\"pid\":\([0-9]*\).*/\1/")"
    sh "$script" >"$tmp/said" || { cat "$tmp/said"; exit 1; }
    now="$("$ferry" daemon status --json | tr -d " \n" | sed "s/.*\"pid\":\([0-9]*\).*/\1/")"
    [ -n "$now" ] && [ "$was" != "$now" ] || { echo "the daemon was not restarted: $was, $now"; exit 1; }
    "$ferry" daemon stop >/dev/null
    cp -r "$dist" "$tmp/broken"; chmod -R u+w "$tmp/broken"
    for file in "$tmp/broken"/ferry-*.tar.gz; do echo x >>"$file"; done
    before="$(cksum <"$ferry")"
    if FERRY_DOWNLOADS="file://$tmp/broken" sh "$script" >"$tmp/said" 2>&1; then echo "a damaged download was installed"; exit 1; fi
    grep -q "checksum differs" "$tmp/said" || { cat "$tmp/said"; exit 1; }
    [ "$before" = "$(cksum <"$ferry")" ] && [ "$(ls -A "$HOME/.local/bin")" = ferry ]
    rm "$ferry"
    echo "  installed, updated while it ran, a damaged download refused, removed"
'

packages() {
    local image platform processor ready
    if [ "$(uname -s)" = Darwin ]; then
        say "This Mac, macOS $(sw_vers -productVersion)"
        mkdir "$work/home" "$work/tmp"
        # shellcheck disable=SC2016
        env -i HOME="$work/home" PATH=/usr/bin:/bin:/usr/sbin:/sbin TMPDIR="$work/tmp" VERSION="$version" \
            FERRY_DOWNLOADS="http://127.0.0.1:$port" script="$out/install.sh" dist="$out" tmp="$work/tmp" \
            sh -eu -c "$walk"
        for processor in arm64 x86_64; do
            if [ "$processor" = arm64 ] && [ "$(uname -m)" != arm64 ]; then
                printf '%sSKIP%s the package for Apple processors does not run here.\n' "$YELLOW" "$RESET"
                continue
            fi
            if ! arch "-$processor" /usr/bin/true 2>/dev/null; then
                printf '%sSKIP%s this Mac cannot run %s programs (Rosetta).\n' "$YELLOW" "$RESET" "$processor"
                continue
            fi
            say "macos-$processor"
            codesign --verify --strict "$(unpacked "macos-$processor")" || die "its signature is not right."
            own_libraries "$(unpacked "macos-$processor")"
            env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin TMPDIR="$work/tmp" \
                "$here/check-package.sh" "$out/ferry-macos-$processor.tar.gz" "$version" ${STORES:+127.0.0.1}
        done
    fi
    for platform in linux/arm64 linux/amd64; do
        processor=arm64
        [ "$platform" = linux/arm64 ] || processor=x86_64
        for image in ubuntu:20.04 debian:12 debian:13 fedora:latest; do
            say "$image, $processor"
            # Fedora's tar uses a call (openat2) that the emulator does not know.
            case "$image $processor $(uname -m)" in
            "fedora:latest x86_64 arm64" | "fedora:latest x86_64 aarch64" | "fedora:latest arm64 x86_64")
                printf '%sSKIP%s Fedora cannot be tried emulated: its tar fails there.\n' "$YELLOW" "$RESET"
                continue
                ;;
            esac
            case "$image" in
            fedora*) ready='command -v curl >/dev/null; dnf -q -y install tar gzip util-linux >/dev/null 2>&1' ;;
            *) ready='{ apt-get update -qq && apt-get install -qq -y --no-install-recommends curl; } >/dev/null 2>&1' ;;
            esac
            # shellcheck disable=SC2016
            in_container "$platform" "$image" "$ready"'
                useradd -m sam; cat >/tmp/walk; chmod a+r /tmp/walk
                mkdir /tmp/home; chown sam /tmp/home
                cat >/tmp/go <<"GO"
export HOME=/tmp/home script=/dist/install.sh dist=/dist tmp="$(mktemp -d)"
sh -eu /tmp/walk
unset FERRY_DATA_DIR FERRY_CONFIG FERRY_SECRETS
sh /scripts/check-package.sh /dist/ferry-linux-'"$processor"'.tar.gz "$VERSION" ${STORES_HOST:+"$STORES_HOST"}
GO
                su sam -s /bin/sh -c "VERSION=$VERSION FERRY_DOWNLOADS=$FERRY_DOWNLOADS STORES_HOST=$STORES_HOST sh -eu /tmp/go"
            ' <<<"$walk"
        done
    done
    say "Alpine, which has no package"
    # shellcheck disable=SC2016
    in_container linux/arm64 alpine:3.22 '
        if sh /dist/install.sh >/tmp/said 2>&1; then echo "it was installed"; exit 1; fi
        grep "another C library" /tmp/said; [ ! -e "$HOME/.local" ]' </dev/null
}

unpacked() {
    mkdir -p "$work/$1"
    tar -xzf "$out/ferry-$1.tar.gz" -C "$work/$1"
    echo "$work/$1/ferry/ferry"
}

# Only what every Mac has, and the oldest macOS as promised.
own_libraries() {
    if otool -L "$1" | tail -n +2 | grep -vE '^[[:space:]]+(/usr/lib/|/System/Library/)'; then
        die "it needs a library that not every Mac has."
    fi
    [ "$(otool -l "$1" | awk '$1 == "minos" { print $2 }')" = 13.0 ] || die "it does not say macOS 13.0."
}

formula() {
    mkdir "$work/tap"
    sed "s|https://github.com/nealhardesty/ferry/releases/download/v#{version}|http://host.docker.internal:$port|" \
        "$out/ferry.rb" >"$work/tap/ferry.rb"
    chmod -R a+rX "$work"
    # shellcheck disable=SC2016
    docker run --rm --add-host host.docker.internal:host-gateway -v "$work/tap:/tap:ro" -v "$out/ferry.rb:/shipped.rb:ro" \
        -e HOMEBREW_NO_AUTO_UPDATE=1 -e HOMEBREW_NO_ANALYTICS=1 -e HOMEBREW_NO_INSTALL_FROM_API=1 \
        -e HOMEBREW_DEVELOPER=1 homebrew/brew:latest bash -euc '
            brew tap-new --no-git ferry/try >/dev/null
            tap="$(brew --repository ferry/try)"
            cp /shipped.rb "$tap/Formula/ferry.rb"
            brew style ferry/try/ferry
            cp -f /tap/ferry.rb "$tap/Formula/ferry.rb"
            brew install ferry/try/ferry
            brew test ferry/try/ferry
            ferry --version
            ls "$(brew --prefix)/share/zsh/site-functions/_ferry" "$(brew --prefix)/etc/bash_completion.d/ferry"
            brew uninstall ferry
            hash -r
            ! command -v ferry'
}

case "${1:-}" in
packages) packages ;;
formula) formula ;;
*) die "usage: try.sh packages | formula" ;;
esac
