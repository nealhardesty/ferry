#!/usr/bin/env bash
# make ios-project: everything `xcodebuild` needs before it can start.
#
#   1. apple/Config/Version.xcconfig, from VERSION (make version-sync).
#   2. The asset catalogue's images, from docs/design/icon.svg.
#   3. The licence notices of the core's crates (make ios-notices).
#   4. apple/Ferry.xcodeproj, from apple/project.yml, with XcodeGen. The
#      project is generated and not in git (ARCHITECTURE §11.2). XcodeGen's
#      cache skips the work when neither the spec nor the file list changed.
#
# The core's package (apple/FerryCore) is not built here: that is
# `make xcframework`, and the ios-* targets call both.
set -euo pipefail
# shellcheck source=scripts/ios/common.sh
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"

need_mac
have xcodegen || die "xcodegen is not installed. Run make setup (or: brew install xcodegen)."

"$ROOT/scripts/version.sh" sync >/dev/null
"$ROOT/scripts/ios/assets.sh"
# A resource of the app, so it must be there before the file list is read.
"$ROOT/scripts/ios/notices.sh"

# XcodeGen resolves the local package while generating, so the folder must
# hold a manifest. `make xcframework` writes the real one.
if [ ! -f "$APPLE/FerryCore/Package.swift" ]; then
    die "apple/FerryCore/ is not built yet. Run make xcframework."
fi

xcodegen generate --spec "$APPLE/project.yml" --project "$APPLE" --use-cache --quiet \
    --cache-path "$BUILD_DIR/xcodegen-cache"
[ -d "$PROJECT" ] || die "XcodeGen did not write ${PROJECT#"$ROOT"/}"
