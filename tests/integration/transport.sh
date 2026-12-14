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
tap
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
