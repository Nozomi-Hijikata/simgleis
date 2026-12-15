#!/usr/bin/env bash
# Exercise observation payloads against an isolated synthetic accessibility list.
set -euo pipefail
cargo build --release --locked --features simgleis/test-driver
# shellcheck source=tests/support/sandbox.sh
source tests/support/sandbox.sh "${CARGO_TARGET_DIR:-target}/release/simgleis"
start_case
"$binary" up >/dev/null
"$binary" launch app -- buyer >/dev/null
export MODE=agent_list
"$binary" observe >full.json
"$binary" observe --compact >compact.json
"$binary" observe --since full.json >delta.json
jq -e '.elements | length == 100' full.json >/dev/null
jq -e '.elements | length == 20' compact.json >/dev/null
jq -e '.added==[] and .removed==[]' delta.json >/dev/null
jq -n --argjson full "$(wc -c < full.json)" --argjson compact "$(wc -c < compact.json)" \
    --argjson delta "$(wc -c < delta.json)" \
    '{backend:"mock",elements:100,visible:20,fullBytes:$full,compactBytes:$compact,unchangedDeltaBytes:$delta}'
"$binary" release >/dev/null
