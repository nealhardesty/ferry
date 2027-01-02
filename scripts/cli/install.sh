#!/bin/sh
# Installs the `ferry` command, or updates it. It puts one program into one
# folder and changes nothing else: no shell file, and nothing as root.
#
#   curl -fsSL https://github.com/nealhardesty/ferry/releases/latest/download/install.sh | sh
#
#   FERRY_INSTALL_DIR   the folder (~/.local/bin)
#   FERRY_VERSION       a version such as 0.14.0 (the newest)
#   FERRY_DOWNLOADS     another place to take the files from
set -eu

stop() {
    echo "ferry: $*" >&2
    exit 1
}

fetch() { # fetch ADDRESS FILE
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL --retry 3 -o "$2" "$1"
    elif command -v wget >/dev/null 2>&1; then
        wget -q -O "$2" "$1"
    else
        stop "curl or wget is needed to download it."
    fi || stop "could not download $1"
}

sum_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1"
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1"
    else
        stop "sha256sum or shasum is needed to check the download."
    fi | cut -d ' ' -f 1
}

which_package() {
    machine="$(uname -m)"
    case "$(uname -s)" in
    Darwin)
        system=macos
        # A shell under Rosetta says x86_64 on an Apple processor.
        if [ "$(sysctl -n hw.optional.arm64 2>/dev/null || echo 0)" = 1 ]; then machine=arm64; fi
        have="$(sw_vers -productVersion)"
        if [ "${have%%.*}" -lt 13 ]; then stop "macOS 13 or later is needed. This is $have."; fi
        ;;
    Linux)
        system=linux
        have="$(getconf GNU_LIBC_VERSION 2>/dev/null | cut -d ' ' -f 2)" || have=""
        if [ -z "$have" ]; then
            stop "this Linux has another C library than glibc (Alpine, for one), for which there is no package."
        fi
        if [ "${have%%.*}" -eq 2 ] && [ "$(echo "${have#*.}" | cut -d . -f 1)" -lt 31 ]; then
            stop "this Linux is too old: glibc 2.31 of 2020 or later is needed, and this is $have."
        fi
        ;;
    *) stop "there is a package for macOS and for Linux, WSL2 included. This is $(uname -s)." ;;
    esac
    case "$machine" in
    arm64 | aarch64) processor=arm64 ;;
    x86_64 | amd64) processor=x86_64 ;;
    *) stop "there is no package for the processor $machine." ;;
    esac
    package="ferry-$system-$processor.tar.gz"
}

main() {
    which_package
    folder="${FERRY_INSTALL_DIR:-${HOME:?}/.local/bin}"
    releases="https://github.com/nealhardesty/ferry/releases"
    if [ -n "${FERRY_DOWNLOADS:-}" ]; then
        from="$FERRY_DOWNLOADS"
    elif [ -n "${FERRY_VERSION:-}" ]; then
        from="$releases/download/v${FERRY_VERSION#v}"
    else
        from="$releases/latest/download"
    fi

    work="$(mktemp -d)"
    new=""
    trap 'rm -rf "$work"; if [ -n "$new" ]; then rm -f "$new"; fi' EXIT
    trap 'exit 1' HUP INT TERM
    echo "Downloading $package"
    fetch "$from/ferry-checksums.txt" "$work/sums"
    fetch "$from/$package" "$work/$package"
    wanted="$(awk -v name="$package" '$2 == name { print $1 }' "$work/sums")"
    if [ -z "$wanted" ] || [ "$(sum_of "$work/$package")" != "$wanted" ]; then
        stop "the download is not what it should be: its checksum differs. Nothing was installed."
    fi
    tar -xzf "$work/$package" -C "$work"
    says="$("$work/ferry/ferry" --version)" || stop "the program does not run on this computer. Nothing was installed."

    mkdir -p "$folder"
    # Beside its place first, so that there is always a whole one.
    new="$folder/.ferry.new.$$"
    cp "$work/ferry/ferry" "$new"
    chmod 755 "$new"
    mv -f "$new" "$folder/ferry"
    new=""
    echo "Installed $says in $folder"

    # One that runs is still the old one.
    if "$folder/ferry" daemon status >/dev/null 2>&1; then
        "$folder/ferry" daemon restart
    fi
    found="$(command -v ferry || true)"
    case ":$PATH:" in
    *":$folder:"*)
        if [ -n "$found" ] && [ "$found" != "$folder/ferry" ]; then
            echo "Another ferry comes first in your PATH: $found"
        fi
        echo "Start with: ferry"
        ;;
    *)
        echo "$folder is not in your PATH. Add this line to your shell's file (~/.zshrc or ~/.bashrc):"
        # shellcheck disable=SC2016  # the shell that reads the line fills it in
        printf '  export PATH="%s:$PATH"\n' "$folder"
        echo "Or start it with: $folder/ferry"
        ;;
    esac
}

# The last line, so that half a download of this does nothing.
main
