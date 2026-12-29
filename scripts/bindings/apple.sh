#!/usr/bin/env bash
# make bindings-swift, make xcframework: the core as the iOS app links it.
#
#   apple.sh bindings      generates the Swift source, C header and module map
#                          into apple/FerryCore/ from a library built for this
#                          machine. Needs no iOS toolchain.
#   apple.sh xcframework   builds the static library for each slice, generates
#                          the bindings from it, and assembles
#                          apple/FerryCore/: an XCFramework holding the
#                          library and header, and a Swift package around it.
#
# Options, from the environment (the Makefile passes them):
#   CONFIG=debug|release   which Cargo profile to build
#   IOS_SLICES=all|sim|device
#                          which slices the XCFramework holds. `make ios-build`
#                          asks only for the one it is about to link.
#   FERRY_BUILD, FERRY_COMMIT
#                          compiled into the library (SPEC §24)
#   FERRY_IOS_OPT_LEVEL    opt-level for release; "s" unless set
#
# Everything written is generated and ignored by git. Nothing is rewritten
# when nothing changed, so Xcode does not relink for no reason.
#
# Layout written:
#   apple/FerryCore/Package.swift
#   apple/FerryCore/Sources/FerryCore/FerryCore.swift        generated Swift
#   apple/FerryCore/FerryCoreFFI.xcframework/                 library + header
#   apple/FerryCore/.built                                    what is in there
set -euo pipefail
# shellcheck source=scripts/lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"

mode="${1:-xcframework}"
case "$mode" in bindings | xcframework) ;; *) die "usage: apple.sh bindings|xcframework" ;; esac

CONFIG="${CONFIG:-debug}"
case "$CONFIG" in
debug) profile_flag="" ;;
release) profile_flag="--release" ;;
*) die "CONFIG must be debug or release, not '$CONFIG'" ;;
esac

slices="${IOS_SLICES:-all}"
case "$slices" in
all) targets="aarch64-apple-ios aarch64-apple-ios-sim" ;;
sim) targets="aarch64-apple-ios-sim" ;;
device) targets="aarch64-apple-ios" ;;
*) die "IOS_SLICES must be all, sim or device, not '$slices'" ;;
esac

core="$ROOT/core"
pkg="$ROOT/apple/FerryCore"
# Where cargo puts what it builds: core/target, unless CARGO_TARGET_DIR says
# otherwise. Reading core/target regardless once generated the bindings from
# a library someone else had built there earlier (SPEC §27, 2026-12-23).
target_dir="${CARGO_TARGET_DIR:-$core/target}"
case "$target_dir" in /*) ;; *) target_dir="$PWD/$target_dir" ;; esac
export CARGO_TARGET_DIR="$target_dir"
stage="$target_dir/ferry-apple/$CONFIG"
manifest="--manifest-path $core/Cargo.toml"
module="FerryCore"
ffi_module="FerryCoreFFI"
lib_name="libferry_ffi.a"

have cargo || die "cargo is not installed. Run make setup."

# install_if_changed SRC DST: copies only when the content differs, so file
# times stay put and nothing downstream rebuilds.
install_if_changed() {
    if [ -f "$2" ] && cmp -s "$1" "$2"; then return 0; fi
    mkdir -p "$(dirname "$2")"
    cp "$1" "$2"
    changed=1
}

# ---- 1. The generator, from the same UniFFI the library links ---------------
say "Building the binding generator (UniFFI $UNIFFI_VERSION)"
# shellcheck disable=SC2086  # $manifest is two words on purpose
cargo build $manifest -p ferry-ffi --features bindgen --bin uniffi-bindgen-swift --locked
bindgen="$target_dir/debug/uniffi-bindgen-swift"
[ -x "$bindgen" ] || die "the binding generator was not built: $bindgen"

# ---- 2. The library ---------------------------------------------------------
# `cargo rustc --crate-type staticlib` builds the archive without ferry-ffi
# declaring one, so an ordinary `cargo build` of the workspace does not pay
# for a static library nobody on a desktop links.
build_lib() { # build_lib [TARGET]
    local target_flag=""
    if [ -n "${1:-}" ]; then target_flag="--target $1"; fi
    # shellcheck disable=SC2086  # deliberate word lists
    cargo rustc $manifest -p ferry-ffi --lib --crate-type staticlib --locked $profile_flag $target_flag
}

if [ "$mode" = "bindings" ]; then
    say "Building the core for this machine ($CONFIG), to read its interface"
    build_lib
    source_lib="$target_dir/$CONFIG/$lib_name"
else
    [ "$(uname -s)" = "Darwin" ] || die "the XCFramework can only be built on a Mac."
    have xcodebuild || die "xcodebuild is not installed. Install Xcode."
    installed="$(rustup target list --installed --toolchain "$(rust_channel)" 2>/dev/null || true)"
    for t in $targets; do
        grep -qx "$t" <<<"$installed" || die "the Rust target $t is not installed. Run make setup."
    done
    # The C parts of the core (SQLite) and rustc itself both read this.
    export IPHONEOS_DEPLOYMENT_TARGET="$IOS_DEPLOYMENT_TARGET"
    if [ "$CONFIG" = "release" ]; then
        # Size matters more than the last few per cent of speed on a phone:
        # the core's hot paths are I/O. The workspace profile stays tuned for
        # the command-line tool; these apply to the iOS library only.
        export CARGO_PROFILE_RELEASE_OPT_LEVEL="${FERRY_IOS_OPT_LEVEL:-s}"
        export CARGO_PROFILE_RELEASE_LTO="fat"
    fi
    source_lib=""
    for t in $targets; do
        say "Building the core for $t ($CONFIG)"
        build_lib "$t"
        [ -n "$source_lib" ] || source_lib="$target_dir/$t/$CONFIG/$lib_name"
    done
fi
[ -f "$source_lib" ] || die "the library was not built: $source_lib"

# ---- 3. The bindings --------------------------------------------------------
say "Generating the Swift bindings"
gen="$stage/gen"
rm -rf "$gen"
mkdir -p "$gen/swift" "$gen/headers/$ffi_module"
# The generator asks cargo where the crate's uniffi.toml is, so it must run
# inside the workspace.
(
    cd "$core"
    "$bindgen" --swift-sources "$source_lib" "$gen/swift"
    "$bindgen" --headers "$source_lib" "$gen/headers/$ffi_module"
    "$bindgen" --modulemap --module-name "$ffi_module" --modulemap-filename module.modulemap \
        "$source_lib" "$gen/headers/$ffi_module"
)
[ -f "$gen/swift/$module.swift" ] || die "the generator did not write $module.swift (check core/crates/ferry-ffi/uniffi.toml)"
[ -f "$gen/headers/$ffi_module/$ffi_module.h" ] || die "the generator did not write $ffi_module.h"

changed=0
install_if_changed "$gen/swift/$module.swift" "$pkg/Sources/$module/$module.swift"

cat >"$gen/Package.swift" <<PACKAGE
// swift-tools-version: 6.0
// Generated by make xcframework. Not in git. Do not edit: change
// scripts/bindings/apple.sh instead.
//
// FerryCore is the Rust core as Swift sees it: the UniFFI-generated source
// in Sources/FerryCore, over the static library in FerryCoreFFI.xcframework.

import PackageDescription

let package = Package(
    name: "$module",
    platforms: [.iOS("$IOS_DEPLOYMENT_TARGET")],
    products: [
        .library(name: "$module", targets: ["$module"])
    ],
    targets: [
        .binaryTarget(name: "$ffi_module", path: "$ffi_module.xcframework"),
        .target(
            name: "$module",
            dependencies: ["$ffi_module"],
            swiftSettings: [.swiftLanguageMode(.v6)],
            // libgit2, in the static library, uses the system's own.
            linkerSettings: [.linkedLibrary("z"), .linkedLibrary("iconv")]
        ),
    ]
)
PACKAGE
install_if_changed "$gen/Package.swift" "$pkg/Package.swift"

if [ "$mode" = "bindings" ]; then
    install_if_changed "$gen/headers/$ffi_module/$ffi_module.h" "$pkg/include/$ffi_module/$ffi_module.h"
    install_if_changed "$gen/headers/$ffi_module/module.modulemap" "$pkg/include/$ffi_module/module.modulemap"
    if [ "$changed" = 1 ]; then echo "Wrote the bindings under apple/FerryCore/"; else echo "The bindings are up to date."; fi
    exit 0
fi

# ---- 4. The XCFramework -----------------------------------------------------
# Rebuilt only when a library, the header or the choice of slices changed.
signature() {
    echo "config=$CONFIG slices=$slices"
    for t in $targets; do
        echo "$t $(cksum <"$target_dir/$t/$CONFIG/$lib_name")"
    done
    echo "header $(cksum <"$gen/headers/$ffi_module/$ffi_module.h")"
    echo "modulemap $(cksum <"$gen/headers/$ffi_module/module.modulemap")"
}
signature >"$stage/built"

xcf="$pkg/$ffi_module.xcframework"
if [ -d "$xcf" ] && [ -f "$pkg/.built" ] && cmp -s "$stage/built" "$pkg/.built"; then
    echo "The XCFramework is up to date ($CONFIG, slices: $slices)."
else
    say "Assembling $ffi_module.xcframework ($CONFIG, slices: $slices)"
    rm -rf "$stage/$ffi_module.xcframework"
    args=""
    for t in $targets; do
        args="$args -library $target_dir/$t/$CONFIG/$lib_name -headers $gen/headers"
    done
    # shellcheck disable=SC2086  # deliberate word list; no path here has spaces
    xcodebuild -create-xcframework $args -output "$stage/$ffi_module.xcframework" >/dev/null
    rm -rf "$xcf" "$pkg/.built"
    mkdir -p "$pkg"
    mv "$stage/$ffi_module.xcframework" "$xcf"
    cp "$stage/built" "$pkg/.built"
    changed=1
fi

for t in $targets; do
    size="$(wc -c <"$target_dir/$t/$CONFIG/$lib_name" | tr -d ' ')"
    note "$t: $((size / 1024 / 1024)) MB static library"
done
if [ "$changed" = 1 ]; then echo "Wrote apple/FerryCore/"; fi
