#!/usr/bin/env bash
# Shared test environment. Source this file before changing directories.
set -euo pipefail
repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
binary=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
base_path=$PATH

finish_case() {
    local rc=$?
    if [[ $rc != 0 && -n ${BENCH_REPORT:-} ]]; then
        mkdir -p "$BENCH_REPORT"
        local log
        for log in "$TEST_ROOT"/state/registry-v1/logs-*/*.log; do
            [[ -f $log ]] || continue
            cp "$log" "$BENCH_REPORT/$(basename "$(dirname "$log")")-$(basename "$log")"
        done
        echo "Benchmark failed. Diagnostic logs: $BENCH_REPORT" >&2
    fi
    if [[ -n ${child:-} ]]; then
        kill -TERM "$child" 2>/dev/null || :
        wait "$child" 2>/dev/null || :
    fi
    if [[ -e $TEST_ROOT/state/registry-v1/runtime.sock ]]; then "$binary" daemon stop >/dev/null || :; fi
    # Direct-mode supervisors outlive the CLI. Release their fake devices while
    # the registry still exists so each supervisor observes its lease ending.
    if [[ -n ${TEST_LIVE:-} ]] && compgen -G "$TEST_ROOT/state/registry-v1/logs-*/endpoint" >/dev/null; then
        (
            cd "$TEST_ROOT"
            export SIMGLEIS_HOME="$TEST_ROOT/state" SIMGLEIS_DAEMON=0 PATH="$TEST_ROOT:$base_path"
            "$binary" status | jq -r '.lanes[] | select(.controllable) | .name' |
                while IFS= read -r name; do
                    "$binary" release --lane "$name" >/dev/null
                done
        )
    fi
    rm -rf "${TEST_ROOT:?}"
}

start_case() {
    local tool
    TEST_ROOT=$(mktemp -d "/tmp/simgleis-test.XXXXXXXX")
    child=''
    trap finish_case EXIT
    cd "$TEST_ROOT"
    export SIMGLEIS_DAEMON=0
    export TEST_ROOT SIMGLEIS_HOME="$TEST_ROOT/state" SIMGLEIS_AGENT=default
    export SIMGLEIS_LANE_MB=1 SIMGLEIS_MAX_LANES=4 SIMGLEIS_RESERVE_MB=0
    export SERVE_SIM_URL=https://invalid.example PATH="$TEST_ROOT:$base_path"
    export SIMGLEIS_DRIVER=serve-sim
    unset TEST_AFTER TEST_LIVE TEST_JPEG TEST_BENCH SIMGLEIS_TRACE_FILE SIMGLEIS_STATS
    unset MODE TEST_SCREEN GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_PREFIX
    for tool in xcrun plutil serve-sim uuidgen; do ln -s "$repo/tests/support/fake.sh" "$tool"; done
    mkdir -p Fixture.app devices/untouched
    echo 'Developer phone' > devices/untouched/name
    jq '.app="Fixture.app"' "$repo/examples/two-lanes.json" > plan.json
}

wait_file() {
    local deadline=$((SECONDS+15))
    until [[ -e $1 ]]; do
        if (( SECONDS >= deadline )); then echo "Timed out waiting for $1" >&2; return 1; fi
        sleep 0.025
    done
}

read_url() {
    local deadline=$((SECONDS+15))
    until grep -q '^http://localhost:' server.log; do
        if (( SECONDS >= deadline )) || ! kill -0 "$child" 2>/dev/null; then cat server.log >&2; return 1; fi
        sleep 0.04
    done
    url=$(grep '^http://localhost:' server.log)
    token=${url##*#}
}

# Bash 3.2 can continue after a failed [[ ... ]] even with errexit enabled.
fail_assertion() {
    echo "Assertion failed at ${BASH_SOURCE[1]}:${BASH_LINENO[0]}" >&2
    exit 1
}

start_dashboard() {
    if [[ $SIMGLEIS_DAEMON == 1 ]]; then
        "$binary" dashboard "$@" >server.log
    else
        "$binary" dashboard "$@" >server.log &
        child=$!
    fi
    read_url
}

stop_dashboard() {
    if [[ $SIMGLEIS_DAEMON == 1 ]]; then
        "$binary" dashboard --stop
    else
        kill -TERM "$child"
        wait "$child" || :
        child=''
    fi
}
