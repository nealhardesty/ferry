#!/usr/bin/env bash
# The packages of the `ferry` command that people download (SPEC §28.15).
#
#   package.sh build [TARGET...]   builds and packs them into dist/cli/
#   package.sh checksums           writes ferry-checksums.txt and the formula
#
# TARGET is one of: macos-arm64 macos-x86_64 linux-arm64 linux-x86_64. None:
# all that this machine can build. The Mac's need a Mac, Linux's need Docker.
# Nothing is published here.
set -euo pipefail
# shellcheck source=scripts/lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"

here="$ROOT/scripts/cli"
out="$ROOT/dist/cli"
version="$(ferry_version)"
# The oldest macOS it runs on. Without this the C parts ask for the one it
# was built on.
mac_min=13.0
jobs="${CARGO_BUILD_JOBS:-4}"

triple() {
    case "$1" in
    macos-arm64) echo aarch64-apple-darwin ;;
    macos-x86_64) echo x86_64-apple-darwin ;;
    linux-arm64) echo aarch64-unknown-linux-gnu ;;
    linux-x86_64) echo x86_64-unknown-linux-gnu ;;
    *) die "unknown package '$1': macos-arm64, macos-x86_64, linux-arm64 or linux-x86_64" ;;
    esac
}

# The licence notices of everything that is linked in (ARCHITECTURE §14).
notices() { # notices TRIPLE OUT
    local found
    found="$(first_version "$(cargo about --version 2>/dev/null || true)")"
    case "$found" in
    "$CARGO_ABOUT_VERSION" | "$CARGO_ABOUT_VERSION".*) ;;
    *) die "cargo-about $CARGO_ABOUT_VERSION is needed for the licence notices (found: ${found:-none}). Run make setup." ;;
    esac
    python3 "$ROOT/scripts/ios/notices.py" accepted "$ROOT/core/about.toml" "$ROOT/deny.toml"
    (cd "$ROOT/core" && cargo fetch --locked --quiet && cargo about generate --format json --locked --offline --fail --target "$1" \
        --config about.toml --manifest-path crates/ferry-cli/Cargo.toml --output-file "$work/about.json") 2>"$work/log" ||
        { cat "$work/log" >&2; die "cargo-about could not account for every crate."; }
    python3 "$ROOT/scripts/ios/notices.py" write "$work/about.json" "$work/notices.json" >/dev/null
    python3 "$here/notices.py" "$work/notices.json" "$ROOT/apple/Ferry/Resources/Acknowledgements-libgit2.txt" "$2"
}

build_mac() { # build_mac TRIPLE
    [ "$(uname -s)" = Darwin ] || die "the Mac's packages are built on a Mac."
    case " $(rustup target list --installed | tr '\n' ' ') " in
    *" $1 "*) ;;
    *) die "the Rust library for $1 is missing: rustup target add $1" ;;
    esac
    # No folder of this computer is in what people download.
    RUSTFLAGS="--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$ROOT=/ferry" \
        CFLAGS="-ffile-prefix-map=${CARGO_HOME:-$HOME/.cargo}=/cargo" MACOSX_DEPLOYMENT_TARGET="$mac_min" cargo build --manifest-path "$ROOT/core/Cargo.toml" \
        --release --locked -p ferry-cli --target "$1"
    built="${CARGO_TARGET_DIR:-$ROOT/core/target}/$1/release/ferry"
}

build_linux() { # build_linux TRIPLE
    have docker || die "the Linux packages are built in a container, and there is no Docker here."
    local image
    image="ferry-cli-build:$(rust_channel)"
    docker build -q -t "$image" --build-arg "RUST=$(rust_channel)" -f "$here/linux.Dockerfile" "$here" >/dev/null
    # The source is read only; what is built stays in a volume for next time.
    docker run --rm -v "$ROOT:/src:ro" -v ferry-cli-build:/build -v "$work:/out" \
        -e CARGO_HOME=/build/cargo -e CARGO_TARGET_DIR=/build/target -e "CARGO_BUILD_JOBS=$jobs" \
        -e "RUSTUP_TOOLCHAIN=$(rust_channel)" -e "FERRY_BUILD=${FERRY_BUILD:-}" -e "FERRY_COMMIT=${FERRY_COMMIT:-}" \
        "$image" sh -c "cargo build --manifest-path core/Cargo.toml --release --locked -p ferry-cli --target $1 &&
            cp /build/target/$1/release/ferry /out/linux-ferry && chmod a+r /out/linux-ferry"
    built="$work/linux-ferry"
}

pack() { # pack NAME
    local folder="$work/ferry"
    rm -rf "$folder"
    mkdir -p "$folder"
    cp "$built" "$folder/ferry"
    chmod 755 "$folder/ferry"
    case "$1" in
    macos-*)
        # Without a person's own certificate the signature names nobody, and
        # macOS asks again after each update for what it guards (V-51).
        codesign --force --options runtime --identifier "$FERRY_BUNDLE_ID.cli" \
            --sign "${FERRY_SIGN_IDENTITY:--}" "$folder/ferry"
        ;;
    esac
    cp "$ROOT/LICENSE" "$folder/LICENSE"
    # The page for a person, without the word that there is no release yet.
    sed '/^> \*\*Not available yet/,/^$/d' "$ROOT/docs/guides/command-line.md" >"$folder/README.md"
    notices "$(triple "$1")" "$folder/THIRD-PARTY-NOTICES.txt"
    mkdir -p "$out"
    # No owner and no Mac attributes: the same on every computer.
    COPYFILE_DISABLE=1 tar -C "$work" --no-xattrs --uid 0 --gid 0 --uname root --gname root -czf "$out/.ferry-$1.tar.gz" ferry 2>/dev/null ||
        tar -C "$work" --owner 0 --group 0 -czf "$out/.ferry-$1.tar.gz" ferry
    mv "$out/.ferry-$1.tar.gz" "$out/ferry-$1.tar.gz"
    note "dist/cli/ferry-$1.tar.gz: $(du -h "$out/ferry-$1.tar.gz" | cut -f1 | tr -d ' ')"
}

cmd_build() {
    [ "$#" -gt 0 ] || {
        [ "$(uname -s)" != Darwin ] || set -- macos-arm64 macos-x86_64
        set -- "$@" linux-arm64 linux-x86_64
    }
    [ -z "$(git -C "$ROOT" status --porcelain -- core VERSION)" ] ||
        warn "core/ has changes that are not committed: the commit in this version is not what is built."
    work="$(mktemp -d "${TMPDIR:-/tmp}/ferry-package.XXXXXX")"
    trap 'rm -rf "$work"' EXIT
    local name
    for name in "$@"; do
        say "Building ferry $version for $name"
        case "$name" in
        macos-*) build_mac "$(triple "$name")" ;;
        *) build_linux "$(triple "$name")" ;;
        esac
        pack "$name"
    done
}

cmd_checksums() {
    cp "$here/install.sh" "$out/install.sh"
    cd "$out"
    local name missing=""
    for name in macos-arm64 macos-x86_64 linux-arm64 linux-x86_64; do
        [ -f "ferry-$name.tar.gz" ] || missing="$missing $name"
    done
    [ -z "$missing" ] || die "these packages are missing:$missing"
    shasum -a 256 ferry-*.tar.gz >ferry-checksums.txt
    sum() { awk -v f="ferry-$1.tar.gz" '$2 == f { print $1 }' ferry-checksums.txt; }
    sed -e "s/@VERSION@/$version/g" \
        -e "s/@MACOS_ARM64@/$(sum macos-arm64)/" -e "s/@MACOS_X86_64@/$(sum macos-x86_64)/" \
        -e "s/@LINUX_ARM64@/$(sum linux-arm64)/" -e "s/@LINUX_X86_64@/$(sum linux-x86_64)/" \
        "$here/ferry.rb.in" >ferry.rb
    ! grep -n '@[A-Z]' ferry.rb || die "the formula has a gap."
    cat ferry-checksums.txt
}

case "${1:-}" in
build) shift && cmd_build "$@" ;;
checksums) cmd_checksums ;;
*) die "usage: package.sh build [TARGET...] | checksums" ;;
esac
