#!/usr/bin/env bash
# Use the same isolated process doubles on both platforms.
set -euo pipefail
devices=${1:-8}
[[ $devices =~ ^([1-9]|1[0-6])$ ]] || { echo 'Expected 1 to 16 devices' >&2; exit 2; }
cargo build --release --locked
mkdir -p build
report=$(mktemp -d "$PWD/build/dashboard.XXXXXXXX")
export BENCH_REPORT="$report" BENCH_REVISION="$(git describe --always --dirty)"
# shellcheck source=tests/support/sandbox.sh
source tests/support/sandbox.sh "${CARGO_TARGET_DIR:-target}/release/simgleis"
start_case
export TEST_LIVE="$repo/tests/support/transport.ts" TEST_JPEG="$TEST_ROOT/before.jpg"
export TEST_AFTER="$TEST_ROOT/after.jpg" TEST_SCREEN="$TEST_ROOT/screen.png" SIMGLEIS_MAX_LANES="$devices"
export SIMGLEIS_STATS=0
for ((i=0; i<devices; i++)); do
    "$binary" up --lane "bench-$i" >/dev/null
done
"$binary" dashboard >server.log &
child=$!
read_url
export BENCH_PID="$child"
bun "$repo/tests/e2e/benchmark.ts" "$devices"
echo "Report: $report/report.json"
