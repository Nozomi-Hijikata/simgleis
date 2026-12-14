#!/usr/bin/env bash
source "$(dirname "$0")/../support/sandbox.sh"
source "$repo/tests/integration/native.sh"
start_case
use_native
export SIMGLEIS_DAEMON=1
"$binary" up --lane primary >/dev/null
"$binary" launch --lane primary app -- buyer >/dev/null
"$binary" dashboard >server.log &
child=$!
read_url
bun "$repo/tests/integration/live.ts" "$binary" primary
[[ $(grep -c '^native-video ' events) == 1 ]] || fail_assertion
