#!/usr/bin/env bash
set -euo pipefail
mode=${1:-renew}
lanes=${2:-1}
samples=${BENCH_SAMPLES:-30}
[[ $mode =~ ^(renew|observe|daemon)$ && $lanes =~ ^([1-9]|1[0-6])$ && $samples =~ ^[1-9][0-9]{0,3}$ ]] || exit 2
if [[ -z ${BENCH_BINARY:-} ]]; then
    cargo build --release --locked
    BENCH_BINARY="${CARGO_TARGET_DIR:-target}/release/simgleis"
fi
mkdir -p build
export BENCH_REPORT=$(mktemp -d "$PWD/build/mcp.XXXXXXXX")
export BENCH_REVISION=${BENCH_REVISION:-$(git describe --always --dirty)}
source tests/support/sandbox.sh "$BENCH_BINARY"
start_case
export SIMGLEIS_DAEMON=${BENCH_DAEMON:-0} TEST_COUNT_TOOLS=1 SIMGLEIS_STATS=0 SIMGLEIS_MAX_LANES=$lanes
for ((i=0;i<lanes;i++)); do
    "$binary" up --lane "bench-$i" >/dev/null
    if [[ $mode == observe ]]; then "$binary" launch --lane "bench-$i" app -- buyer >/dev/null; fi
done
if [[ $mode == daemon ]]; then
    "$binary" daemon start
    export SIMGLEIS_DAEMON=1
fi
bun "$repo/tests/integration/mcp-bench.ts" "$binary" "$mode" "$lanes" "$samples"
if [[ $SIMGLEIS_DAEMON == 1 ]]; then "$binary" daemon stop; export SIMGLEIS_DAEMON=0; fi
for ((i=0;i<lanes;i++)); do "$binary" release --lane "bench-$i"; done
echo "Report: $BENCH_REPORT/report.json"
