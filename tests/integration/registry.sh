#!/usr/bin/env bash

migrate_registry() {
    local dir="$SIMGLEIS_HOME/registry-v1" key other lease
    mkdir -p "$dir"
    key=$(uuidgen)
    other=$(uuidgen)
    lease=$(uuidgen)
    jq -n --arg key "$key" --arg lease "$lease" --arg tree "$PWD" '{
        key:$key,name:"legacy",udid:null,device:"test",runtime:"test",
        owner:{worktree:$tree,agent:"default"},phase:"preparing",
        lease:$lease,expires:4102444800,ttl:3600,shared:false
    }' >"$dir/$key.json"
    # Two active rows with the same name must roll back the entire import.
    jq --arg key "$other" --arg lease "$(uuidgen)" '.key=$key | .lease=$lease' "$dir/$key.json" >"$dir/$other.json"
    reject status
    [[ -f $dir/$key.json && -f $dir/$other.json ]] || fail_assertion
    rm "$dir/$other.json"
    sg status | jq -e --arg lease "$lease" '.lanes|length==1 and .[0].lease==$lease' >/dev/null
    [[ -s $dir/state.sqlite3 && -s $dir/legacy/$key.json && ! -e $dir/$key.json ]] || fail_assertion
    # Resume between the commit and the archive rename.
    mv "$dir/legacy/$key.json" "$dir/$key.json"
    sg status | assert_json '.lanes[0].name=="legacy"'
    jq '.name="unexpected"' "$dir/legacy/$key.json" >"$dir/$key.json"
    reject status
    rm "$dir/$key.json"
    sg status | assert_json '.lanes[0].name=="legacy"'
}

telemetry() {
    sg up --lane probe
    sg launch --lane probe app -- never-record-this
    reject tap --lane probe 2 0
    SIMGLEIS_STATS=0 sg renew --lane probe
    sg release --lane probe
    sg stats --lane probe | assert_json '.samples==4 and any(.operations[]; .operation=="tap" and .failures==1 and .p95Ms==null)'
    sg stats --lane different | assert_json '.samples==0'
    sg trace --limit 2 | assert_json '(.traceEvents|length)==2 and .traceEvents[0].args.success==false and .traceEvents[1].name=="release"'
    sg trace | assert_json '(tostring|contains("never-record-this")|not)'
    sg trace --failed --limit 1 | assert_json '(.traceEvents|length)==1 and .traceEvents[0].name=="tap"'
    sg stats --operation launch --lane probe --limit 1 | assert_json '.samples==1 and .operations[0].p99Ms==.operations[0].maxMs'
    sg stats --operation launch --failed | assert_json '.samples==0'
    sg stats --last-secs 600 --origin cli --succeeded --min-ms 0 | assert_json '.samples==3'
    sg stats --origin dashboard | assert_json '.samples==0'
    sg stats --min-ms 4294967295 | assert_json '.samples==0'
    local pid
    pid=$(sg trace --failed | jq -er '.traceEvents[0].pid')
    sg trace --pid "$pid" --failed | assert_json '.traceEvents[0].name=="tap"'
    reject stats --failed --succeeded
    reject trace --last-secs 0
    reject stats --pid 0
    reject stats --limit 0
    sg up --lane other
    sg stats --all-lanes --sort count | assert_json '.operations[0] | .lane==null and .operation=="up" and .count==2 and .failureRate==0 and .totalMs>=.maxMs'
    sg stats --sort failures | assert_json '.operations[0] | .operation=="tap" and .failureRate==1 and .failedP95Ms==.totalMs and .p95Ms==null'
    sg stats --sort p95 | assert_json '.operations[-1].operation=="tap"'
    sg stats --sort total | assert_json '[.operations[].totalMs] | . == (sort | reverse)'
    sg release --lane other
}
