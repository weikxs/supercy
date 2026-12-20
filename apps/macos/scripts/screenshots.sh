#!/usr/bin/env bash
# Renders the app's real windows with demo data to PNG files for the README, offscreen, through
# the SupercyScreenshots test bundle (Tests/SupercyScreenshots): history panel, settings, editor
# and a pin, in light and dark. No screen capture (no Screen Recording permission), an in-memory
# pasteboard and keystore, everything else isolated under /tmp/supercy as for the unit tests.
# Run by the Screenshots workflow; on a Mac: apps/macos/scripts/screenshots.sh <output folder>
set -euo pipefail
# shellcheck source-path=SCRIPTDIR
# shellcheck source=common.sh
. "$(dirname "$0")/common.sh"

if [[ $# -ne 1 ]]; then
  echo "usage: $0 <output folder>" >&2
  exit 2
fi
mkdir -p "$1"
out=$(cd "$1" && pwd)

require_quiet_host
require_no_trial
check_kit_isolation
"$app_dir/scripts/build-core.sh"

rm -rf "$SANDBOX"
mkdir -p "$SANDBOX/home" "$SANDBOX/tmp" "$SANDBOX/DerivedData"
trap 'rm -rf "$SANDBOX"' EXIT

cd "$app_dir"
env HOME="$SANDBOX/home" CFFIXED_USER_HOME="$SANDBOX/home" TMPDIR="$SANDBOX/tmp/" \
  TEST_RUNNER_HOME="$SANDBOX/home" TEST_RUNNER_CFFIXED_USER_HOME="$SANDBOX/home" TEST_RUNNER_TMPDIR="$SANDBOX/tmp/" \
  TEST_RUNNER_SUPERCY_SCREENSHOTS_DIR="$out" \
  xcodebuild test \
    -project Supercy.xcodeproj -scheme SupercyScreenshots \
    -destination 'platform=macOS,arch=arm64' \
    -derivedDataPath "$SANDBOX/DerivedData" \
    -jobs "$BUILD_JOBS" -parallel-testing-enabled NO \
    2>&1 | grep -E '^(Test Suite|Test Case .* (passed|failed|skipped)|.*error:|.*warning:|\*\* (TEST|BUILD) )|Executed' || true
test "${PIPESTATUS[0]}" -eq 0
ls -l "$out"
