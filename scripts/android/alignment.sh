#!/usr/bin/env bash
# Fails unless every loadable segment of a native library is aligned to 16 KB
# or more, which Android devices with 16 KB memory pages need to load it at
# all (SPEC §20.4).
#
#   alignment.sh <library.so>...
set -euo pipefail
# shellcheck source=scripts/android/env.sh
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

[ "$#" -gt 0 ] || die "usage: alignment.sh <library.so>..."
android_ndk
readelf="$(find "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt" -maxdepth 3 -name llvm-readelf 2>/dev/null | head -n 1)"
[ -x "$readelf" ] || die "llvm-readelf was not found in the NDK at $ANDROID_NDK_HOME"

for lib in "$@"; do
    loads="$("$readelf" --program-headers --wide "$lib" | awk '$1 == "LOAD" { print $NF }')"
    [ -n "$loads" ] || die "$lib has no loadable segment: it is not a library"
    for align in $loads; do
        if [ "$((align))" -lt 16384 ]; then
            die "$lib has a segment aligned to $((align)) bytes. Devices with 16 KB pages cannot load it."
        fi
    done
done
