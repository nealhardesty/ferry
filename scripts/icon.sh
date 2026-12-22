#!/usr/bin/env bash
# make icon: renders the app icon from its master artwork.
#
# docs/design/icon.svg is the only committed copy. This writes PNGs into
# dist/icon/, which is not in git, at the sizes the platforms ask for.
set -euo pipefail
# shellcheck source=scripts/lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
src="$root/docs/design/icon.svg"
out="$root/dist/icon"

[ -f "$src" ] || die "the icon artwork is missing: docs/design/icon.svg"
have rsvg-convert || die "rsvg-convert is not installed. On a Mac: brew install librsvg"

mkdir -p "$out"
# 1024: App Store and the iOS asset catalogue. 512: Play listing.
# 432: Android adaptive layer at xxxhdpi. 180: iPhone home screen at 3x.
for size in 1024 512 432 180; do
    rsvg-convert --width "$size" --height "$size" "$src" --output "$out/ferry-$size.png"
    echo "Wrote dist/icon/ferry-$size.png"
done
