#!/usr/bin/env bash
# shellcheck source=tests/sandbox.sh
source "$(dirname "$0")/sandbox.sh"
start_case
export TEST_LIVE="$repo/tests/transport.mjs" TEST_JPEG="$TEST_ROOT/fixture.jpg"
export TEST_SCREEN="$TEST_ROOT/fixture.png" SIMGLEIS_MAX_LANES=8
for i in {0..7}; do
    role=buyer
    if (( i >= 4 )); then role=seller; fi
    lane=$role-demo-8ce0b6-$i
    "$binary" up --lane "$lane" >/dev/null
    "$binary" launch --lane "$lane" app -- "$role" >/dev/null
done
"$binary" dashboard >server.log &
child=$!
read_url
node "$repo/tests/dashboard.mjs"
lane=buyer-demo-8ce0b6-1
tap() { "$binary" tap --lane "$lane" .5 .5; }
tap
tap
[[ $(grep -c '^tap ' events) == 6 && $(grep -c '^socket ' events) == 1 ]]
touch drop
if tap 2>error; then exit 1; fi
grep -q 'not confirmed' error
rm drop
[[ $(grep -c '^tap ' events) == 7 ]]
tap
[[ $(grep -c '^socket ' events) == 2 ]]
touch reject
if tap 2>error; then exit 1; fi
grep -q 'rejected touch' error
node "$repo/tests/live.mjs" "$binary" "$lane"
kill -TERM "$child"
wait "$child" || :
: >server.log
"$binary" dashboard --view-only >server.log &
child=$!
read_url
node "$repo/tests/live.mjs" "$binary" buyer-demo-8ce0b6-0 view-only
rm reject
(
    # shellcheck source=scripts/demo.sh
    source "$repo/scripts/demo.sh"
    export TEST_BENCH=1
    bin=$binary build=$TEST_ROOT runtime=mock device=mock
    suffix=fixture names=(buyer-demo-8ce0b6-0 seller-demo-8ce0b6-5) workers=()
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
echo "Dashboard checks passed"
