#!/usr/bin/env bash
# Proves the QR codes docs/guides/google-client-link.html draws can be read:
# runs the page's own encoder under Node for client IDs of several lengths
# and has macOS (Core Image) read each code back. The IDs are made here and
# belong to nobody.
set -euo pipefail
# shellcheck source=scripts/ios/common.sh
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"

need_mac
have node || die "this check needs Node to run the page's script. Install Node, or skip it: nothing else depends on it."
have swift || die "this check needs swift to read the codes back."
page="$ROOT/docs/guides/google-client-link.html"
[ -f "$page" ] || die "no page at ${page#"$ROOT"/}."

work="$(mktemp -d "${TMPDIR:-/tmp}/ferry-client-link.XXXXXX")"
trap 'rm -rf "$work"' EXIT

# The page's script, as a module.
awk '/^<script>$/ { on = 1; next } /^<\/script>$/ { on = 0 } on' "$page" >"$work/page.js"
cat >"$work/make.js" <<'JS'
const { QR, findClientID, ferryLink } = require(process.argv[2]);
const out = process.argv[3], fs = require("fs");
const letters = "abcdefghijklmnopqrstuvwxyz0123456789";
function key(length, seed) {
  let text = "";
  for (let i = 0; i < length; i++) text += letters[(seed * 7 + i * 11) % letters.length];
  return text;
}
// Shapes Google has used, and longer and shorter ones around them.
const cases = [[8, 8], [12, 32], [12, 40], [21, 32], [12, 64], [24, 120]];
const lines = [];
cases.forEach(([digits, length], n) => {
  const id = "1234567890123456789012345".slice(0, digits) + "-" + key(length, n) + ".apps.googleusercontent.com";
  const pasted = "Client ID\t" + id.toUpperCase() + "\n";
  const found = findClientID(pasted);
  if (found !== id) throw new Error("the page did not find the ID in pasted text: " + digits + "/" + length);
  const reversed = "com.googleusercontent.apps." + id.replace(".apps.googleusercontent.com", "");
  if (findClientID(reversed) !== id) throw new Error("the page did not find the ID in a reversed scheme");
  const link = ferryLink(found), m = QR.matrix(link);
  fs.writeFileSync(out + "/code-" + n + ".txt", m.map(row => row.map(d => (d ? "1" : "0")).join("")).join("\n") + "\n");
  lines.push(n + "\t" + link + "\t" + m.length);
});
if (findClientID("nothing here") !== null) throw new Error("the page found an ID where there is none");
fs.writeFileSync(out + "/cases.tsv", lines.join("\n") + "\n");
JS
node "$work/make.js" "$work/page.js" "$work"

cat >"$work/read.swift" <<'SWIFT'
import CoreImage
import Foundation

// read.swift <matrix file>: draws the modules and prints what the code says.
let rows = try String(contentsOfFile: CommandLine.arguments[1], encoding: .utf8).split(separator: "\n").map(Array.init)
let quiet = 4, scale = 8, side = (rows.count + quiet * 2) * scale
var pixels = [UInt8](repeating: 255, count: side * side)
for (r, row) in rows.enumerated() {
    for (c, cell) in row.enumerated() where cell == "1" {
        for y in 0..<scale {
            for x in 0..<scale { pixels[((r + quiet) * scale + y) * side + (c + quiet) * scale + x] = 0 }
        }
    }
}
let provider = CGDataProvider(data: Data(pixels) as CFData)!
let image = CGImage(
    width: side, height: side, bitsPerComponent: 8, bitsPerPixel: 8, bytesPerRow: side,
    space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGBitmapInfo(rawValue: 0), provider: provider, decode: nil,
    shouldInterpolate: false, intent: .defaultIntent)!
let detector = CIDetector(ofType: CIDetectorTypeQRCode, context: nil, options: [CIDetectorAccuracy: CIDetectorAccuracyHigh])!
let found = detector.features(in: CIImage(cgImage: image)).compactMap { ($0 as? CIQRCodeFeature)?.messageString }
print(found.first ?? "")
SWIFT
swiftc -O -o "$work/read" "$work/read.swift" 2>"$work/swiftc.log" || {
    cat "$work/swiftc.log" >&2
    die "the reader did not compile."
}

failed=0
while IFS="$(printf '\t')" read -r n link size; do
    got="$("$work/read" "$work/code-$n.txt")"
    if [ "$got" = "$link" ]; then
        printf '    ok   %s modules, %s characters, read back the same\n' "$size" "${#link}"
    else
        printf '    %sno%s   %s modules, %s characters: read back as "%s"\n' "$RED" "$RESET" "$size" "${#link}" "$got" >&2
        failed=1
    fi
done <"$work/cases.tsv"
[ "$failed" = 0 ] || die "a QR code from the page could not be read back."
say "Every QR code the page drew was read back by macOS."
