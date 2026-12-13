#!/usr/bin/env bash
# shellcheck source=tests/support/sandbox.sh
source "$(dirname "$0")/../support/sandbox.sh"
start_case
export TEST_LIVE="$repo/tests/support/transport.ts"
export TEST_BENCH=1
names=(buyer-fixture seller-fixture)
for lane in "${names[@]}"; do
    "$binary" up --lane "$lane" >/dev/null
    "$binary" launch --lane "$lane" app -- "${lane%-*}" >/dev/null
done
(
    # shellcheck source=scripts/demo.sh
    source "$repo/scripts/demo.sh"
    bin=$binary build=$TEST_ROOT runtime=mock device=mock
    suffix=fixture workers=()
    benchmark 3
)
jq -e '.samples==3 and (.lanes|length)==2 and all(.lanes[]; .verifiedTaps==4 and (.warmMs|length)==3 and .p50Ms<=.p95Ms)' bench-fixture/report.json >/dev/null
jq -e '[.traceEvents[]|select(.name=="tap")]|length==8' bench-fixture/trace.json >/dev/null
jq -e '[.traceEvents[]|select(.name=="dispatch-tap")]|length==8' bench-fixture/trace.json >/dev/null
jq -L "$repo/scripts" -s -f "$repo/scripts/compare.jq" bench-fixture/report.json bench-fixture/report.json | jq -e 'length==3 and all(.[]; .deltaMs==0)' >/dev/null
jq '.backend="simulator"' bench-fixture/report.json >incompatible.json
if jq -L "$repo/scripts" -s -f "$repo/scripts/compare.jq" bench-fixture/report.json incompatible.json 2>/dev/null; then exit 1; fi
jq '.lanes[].name += "-other"' bench-fixture/report.json >other.json
jq -L "$repo/scripts" -s -f "$repo/scripts/summary.jq" bench-fixture/report.json other.json | jq -e '.runCount==2 and .warmSamples==12' >/dev/null
