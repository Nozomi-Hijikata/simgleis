#!/usr/bin/env bash
# shellcheck source=tests/support/sandbox.sh
source "$(dirname "$0")/../support/sandbox.sh"
start_case
export SIMGLEIS_DAEMON=${TEST_DAEMON:-1}
export TEST_LIVE="$repo/tests/support/transport.ts" TEST_JPEG="$TEST_ROOT/fixture.jpg"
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
bun "$repo/tests/e2e/dashboard.ts"
lane=buyer-demo-8ce0b6-1
# A CLI tap on the same lane must reuse the browser input connection.
"$binary" tap --lane "$lane" .5 .5
[[ $(grep -c "^tap " events) == 7 && $(grep -c "^socket " events) == 2 ]] || fail_assertion
kill -TERM "$child"
wait "$child" || :
: >server.log
"$binary" dashboard --view-only >server.log &
child=$!
read_url
bun "$repo/tests/e2e/view-only.ts"
echo "Dashboard checks passed"
