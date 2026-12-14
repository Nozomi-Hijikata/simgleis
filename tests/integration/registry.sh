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
    reject stats --limit 0
}
