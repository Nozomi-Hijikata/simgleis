#!/usr/bin/env bash
# Real device work stays on one randomly named, disposable fixture lane.
set -euo pipefail
source "$(dirname "$0")/demo.sh"
cd "$root"
[[ $(uname -sm) == "Darwin arm64" ]] || die "Apple Silicon with Xcode required"
export BENCH_SAMPLES=${BENCH_SAMPLES:-10}
[[ $BENCH_SAMPLES =~ ^([5-9]|[1-9][0-9]|100)$ ]] || die "Expected 5 to 100 pairs"
export SIMGLEIS_DAEMON=0 SIMGLEIS_DRIVER=native SIMGLEIS_STATS=0
unset SIMGLEIS_AX_MODE
cargo build --locked --release --target-dir "$root/target" -p simgleis
cargo build --locked --release --target-dir "$root/target" -p native --example native_bench
choice=$(xcrun simctl list --json | select_device "${BENCH_RUNTIME:-}" "${BENCH_DEVICE:-}")
IFS=$'\t' read -r runtime device <<<"$choice"
bundle=$(jq -er .bundleId examples/two-lanes.json)
mkdir -p "$build"
dir=$(mktemp -d "$build/native.XXXXXXXX")
echo "Benchmark: $dir"
app="$dir/LaneFixture.app"
build_app "$bundle"
name="bench-$(uuidgen | tr '[:upper:]' '[:lower:]' | cut -c1-12)"
names=("$name")
workers=()
view_only=false
trap cleanup_demo EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
stage_lane "$name" buyer
SIMGLEIS_BENCH_UDID=$("$bin" status | jq -er --arg name "$name" '.lanes[] | select(.name==$name and .controllable and .state=="ready") | .udid')
export SIMGLEIS_BENCH_UDID
uptime >"$dir/load.txt"
"$root/target/release/examples/native_bench" >"$dir/samples.json"
jq --arg revision "$(git describe --always --dirty)" --arg host "$(uname -mrs)" \
    --arg xcode "$(xcodebuild -version)" --arg runtime "$runtime" --arg device "$device" \
    '. + {revision:$revision,host:$host,xcode:$xcode,runtime:$runtime,device:$device}' \
    "$dir/samples.json" >"$dir/report.json"
echo "Report: $dir/report.json"
jq -s -f scripts/native-check.jq "$dir/report.json"
