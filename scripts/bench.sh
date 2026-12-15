#!/usr/bin/env bash
# Linux runs the real CLI against isolated process doubles. Never use host lanes.
set -euo pipefail
devices=$1 samples=$2
case $(uname -s) in
    Darwin) exec bash scripts/demo.sh --bench "$samples" --devices "$devices" ;;
    Linux) ;;
    *) echo "Benchmarks require macOS or Linux." >&2; exit 2 ;;
esac
device_pattern='^([1-9]|1[0-6])$'
[[ $devices =~ $device_pattern && $samples =~ ^[1-9][0-9]{0,2}$ ]] || {
    echo "Expected 1 to 16 simulated devices and 1 to 999 warm samples." >&2
    exit 2
}
echo "Linux benchmark using simulator doubles. Timings include simulated input." >&2
# shellcheck source=scripts/demo.sh
source scripts/demo.sh
if [[ ${SIMGLEIS_PROFILE_BENCH:-0} == 1 ]]; then
    build_cli
else
    cargo build --release --locked --features simgleis/test-driver --target-dir "$root/target"
fi
mkdir -p "$build"
# shellcheck source=tests/support/sandbox.sh
source tests/support/sandbox.sh "$bin"
start_case
export TEST_BENCH=1 SIMGLEIS_STATS=0 SIMGLEIS_MAX_LANES="$devices"
runtime=mock device=mock
suffix=$(uuidgen | cut -c1-10)
export BENCH_REPORT="$build/bench-$suffix"
names=()
workers=()
for ((i=0; i<devices; i++)); do
    role=buyer
    if ((i%2)); then role=seller; fi
    name="$role-$suffix-$((i+1))"
    names+=("$name")
    "$binary" up --lane "$name" >/dev/null
    "$binary" launch --lane "$name" app -- "$role" >/dev/null
done
benchmark "$samples"
