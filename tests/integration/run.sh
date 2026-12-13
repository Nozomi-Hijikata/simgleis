#!/usr/bin/env bash
# Each case owns an isolated registry and a process-level simulator double.
# shellcheck source=tests/support/sandbox.sh
source "$(dirname "$0")/../support/sandbox.sh"
# shellcheck source=scripts/demo.sh
source "$repo/scripts/demo.sh"
checker="$repo/.agents/skills/simgleis/scripts/report.sh"

sg() { "$binary" "$@"; }
expect_exit() {
    local expected=$1 actual=0
    shift
    "$@" >output.log 2>error.log || actual=$?
    if [[ $expected != "$actual" ]]; then
        echo "Expected $expected, got $actual for $*" >&2
        cat output.log error.log >&2
        return 1
    fi
}
reject() { expect_exit 2 sg "$@"; }
field() { jq -er "$1" <<< "$2"; }
assert_json() { jq -e "$1" >/dev/null; }
event_order() { awk -v pattern="$1" '$1 ~ pattern {print $1}' events | paste -sd ' ' -; }
save_plan() { jq "$@" plan.json >new.json; mv new.json plan.json; }
report() { jq -e ".lanes | $1" runs/*/report.json >/dev/null; }
launch_buyer() { sg launch app -- buyer; }
stop_child() {
    local status=0
    kill -TERM "$child"
    wait "$child" || status=$?
    child=''
    [[ $status == "$1" ]] || fail_assertion
}

suite=$2 test_case=$3
source "$repo/tests/integration/$suite.sh"
set -E
trap 'echo "Failed $suite::$test_case at ${BASH_SOURCE[0]}:$LINENO: $BASH_COMMAND" >&2' ERR
start_case
"$test_case" >/dev/null
[[ $(<devices/untouched/name) == "Developer phone" ]] || fail_assertion
