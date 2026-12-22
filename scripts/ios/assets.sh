#!/usr/bin/env bash
# make ios-assets: renders the images in the asset catalogue from the master
# artwork, docs/design/icon.svg. The PNGs are generated and not in git; the
# catalogue's Contents.json files, which name them, are.
#
#   AppIcon-1024.png        the app icon. Opaque: the store refuses an icon
#                           with an alpha channel.
#   FerryMark{,@2x,@3x}.png the mark on the launch screen and the About screen.
#
# Nothing is rendered again unless the artwork is newer than the PNG.
set -euo pipefail
# shellcheck source=scripts/ios/common.sh
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"

src="$ROOT/docs/design/icon.svg"
catalog="$APPLE/Ferry/Resources/Assets.xcassets"
[ -f "$src" ] || die "the icon artwork is missing: docs/design/icon.svg"
[ -d "$catalog" ] || die "the asset catalogue is missing: ${catalog#"$ROOT"/}"

# render SIZE OUT [opaque]
render() {
    local size="$1" out="$2" opaque="${3:-}"
    if [ -f "$out" ] && [ ! "$src" -nt "$out" ]; then return 0; fi
    have rsvg-convert || die "rsvg-convert is not installed. Run make setup (or: brew install librsvg)."
    rsvg-convert --width "$size" --height "$size" --background-color "#0B3954" "$src" --output "$out.tmp.png"
    if [ -n "$opaque" ]; then
        # rsvg-convert always writes an alpha channel. A round trip through
        # a format that has none removes it.
        have sips || die "sips is missing; it ships with macOS."
        sips -s format bmp "$out.tmp.png" --out "$out.tmp.bmp" >/dev/null
        sips -s format png "$out.tmp.bmp" --out "$out.tmp.png" >/dev/null
        rm -f "$out.tmp.bmp"
    fi
    mv "$out.tmp.png" "$out"
    echo "Rendered ${out#"$ROOT"/}"
}

render 1024 "$catalog/AppIcon.appiconset/AppIcon-1024.png" opaque
render 120 "$catalog/FerryMark.imageset/FerryMark.png"
render 240 "$catalog/FerryMark.imageset/FerryMark@2x.png"
render 360 "$catalog/FerryMark.imageset/FerryMark@3x.png"
