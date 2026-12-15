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

jq '.driver="native"' other.json >other-driver.json
if jq -L "$repo/scripts" -s -f "$repo/scripts/summary.jq" bench-fixture/report.json other-driver.json 2>/dev/null; then
    echo "Cannot pool timings from different drivers" >&2
    exit 1
fi

# No Xcode required. Exercise the same comparison gate used on the Mac reports.
native_check() { jq -s -f "$repo/scripts/native-check.jq" "$@"; }
jq -n '
    def read($n): {ms:100,walkMs:8,gridMs:92,probes:$n,elements:8};
    {version:1,errors:0,host:"mac",runtime:"ios",device:"iphone",xcode:"xcode",revision:"a",
     samples:5,matchedPairs:5,
     pairs:[range(5)|{adaptive:read(150),exhaustive:read(300),presence:read(0)}],
     live:{firstMs:150,verifiedTaps:5,rounds:[range(5)|{dispatchMs:40,frameMs:72,verifiedMs:80,attempts:1,jpegBytes:123}]}}
' >native.json
native_check native.json | jq -e '.adaptiveMs.p95==100' >/dev/null
native_check native.json native.json | jq -e 'all(.[];.regression==false)' >/dev/null
for edit in '.host="other"' '.errors=1' '.matchedPairs=4' '.pairs|=.[1:]' '.live.verifiedTaps=4' \
    '.pairs[0].presence.probes=1' '.pairs[0].adaptive.elements=2' '.pairs[].adaptive.probes=151' \
    '.pairs[0].adaptive.ms=130' '.live.rounds[].verifiedMs=140' '.live.rounds[0].jpegBytes=0'; do
    jq "$edit" native.json >worse.json
    if native_check native.json worse.json >/dev/null 2>&1; then
        echo "Native benchmark accepted $edit" >&2
        exit 1
    fi
done
