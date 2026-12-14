#!/usr/bin/env bash
# shellcheck source=tests/support/sandbox.sh
source "$(dirname "$0")/../support/sandbox.sh"
start_case
export SIMGLEIS_DAEMON=${TEST_DAEMON:-1}
export TEST_LIVE="$repo/tests/support/transport.ts" TEST_JPEG="$TEST_ROOT/fixture.jpg"
printf '\377\330\377\331' >"$TEST_JPEG"
lane=primary
for name in primary secondary; do
    "$binary" up --lane "$name" >/dev/null
    "$binary" launch --lane "$name" app -- buyer >/dev/null
done
"$binary" dashboard >server.log &
child=$!
read_url
tap() { "$binary" tap --lane "$lane" .5 .5; }
observe(){ "$binary" observe --compact --lane "$lane"; }
observe | jq -e '.elements[0].id=="buyer.open"' >/dev/null
observe >/dev/null
if [[ $SIMGLEIS_DAEMON == 1 ]]; then
    [[ $(grep -c '^ax-connect ' events) == 1 ]] || fail_assertion
    # A slow read owns the lane. Dashboard input must wait, then validate its lease.
    source "$repo/tests/integration/dashboard.sh"
    target=$("$binary" status | jq -c '.lanes[] | select(.name=="primary")')
    touch ax-hold
    observe >held.log 2>&1 & held=$!
    wait_file ax-held
    api inspect 200 inspected "$target" & queued=$!
    "$binary" renew --lane secondary >/dev/null
    rm ax-hold
    if wait "$held"; then fail_assertion; fi
    wait "$queued"
    jq -e '.elements[0].id=="buyer.open"' inspected >/dev/null
fi
bun "$repo/tests/integration/ax.ts" "$binary" "$lane"
touch ax-close; observe >/dev/null; rm ax-close
observe >/dev/null
for marker in ax-fail ax-invalid; do
    touch "$marker"
    if observe 2>error; then exit 1; fi
    rm "$marker"
done
"$binary" tap-id --lane "$lane" buyer.open --observe --wait-for buyer.cart | jq -e '.elements[0].id=="buyer.cart"' >/dev/null
if grep -qE '^(ax|stream) ' events; then fail_assertion; fi
tap
[[ $(grep -c '^tap ' events) == 2 && $(grep -c '^socket ' events) == 1 ]] || fail_assertion
touch drop
if tap 2>error; then exit 1; fi
grep -q 'not confirmed' error
rm drop
[[ $(grep -c '^tap ' events) == 3 ]] || fail_assertion
tap
[[ $(grep -c '^socket ' events) == 2 ]] || fail_assertion
touch reject
if tap 2>error; then exit 1; fi
grep -q 'rejected touch' error
rm reject
# A dead video channel must leave AX polling active without a reconnect loop.
touch disconnect
"$binary" wait --stable --lane "$lane"
rm disconnect
[[ $(grep -c '^stream ' events) == 1 ]] || fail_assertion
bun "$repo/tests/integration/control.ts"
bun "$repo/tests/integration/live.ts" "$binary" "$lane"
kill -TERM "$child"
wait "$child" || :
: >server.log
"$binary" dashboard --view-only >server.log &
child=$!
read_url
bun "$repo/tests/integration/live.ts" "$binary" secondary view-only
bun "$repo/tests/integration/control.ts" view-only
