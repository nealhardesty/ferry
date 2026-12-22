#!/usr/bin/env bash
# Prints the failed tests in a result bundle, with their messages.
#   test-failures.sh <path.xcresult>
set -euo pipefail
# shellcheck source=scripts/ios/common.sh
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"

result="${1:-$BUILD_DIR/test.xcresult}"
[ -d "$result" ] || die "no result bundle at $result"
xcrun xcresulttool get test-results summary --path "$result" 2>/dev/null | python3 -c '
import json, sys
try:
    summary = json.load(sys.stdin)
except ValueError:
    sys.exit(0)
print("%s passed, %s failed, %s skipped" % (
    summary.get("passedTests", "?"), summary.get("failedTests", "?"), summary.get("skippedTests", "?")))
for failure in summary.get("testFailures", []):
    print("FAILED %s" % failure.get("testName", "?"))
    for line in (failure.get("failureText") or "").splitlines()[:12]:
        print("       " + line[:400])
'
