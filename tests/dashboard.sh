#!/usr/bin/env bash
# shellcheck source=tests/sandbox.sh
source "$(dirname "$0")/sandbox.sh"
start_case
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
[[ $(grep -c '^tap ' events) == 1 ]]
echo 'Dashboard checks passed'
