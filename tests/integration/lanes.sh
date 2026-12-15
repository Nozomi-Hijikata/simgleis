#!/usr/bin/env bash

persistent() {
    first=$(sg acquire --name one)
    id=$(field .udid "$first")
    assert_json '.name=="one" and .state=="ready"' <<< "$first"
    sg up --lane one | assert_json ".udid==\"$id\""
    reject up --lane one --agent other
    reject tap --lane one --agent other .5 .5
    reject release --lane one --agent other
    sg --lane one install Fixture.app
    sg --lane one launch dev.simgleis.LaneFixture -- --scenario buyer
    sg inspect --lane one | assert_json '.elements[0].id=="buyer.open"'
    reject tap --lane one 1.1 0
    sg tap --lane one .5 .5
    sg wait --lane one buyer.cart
    sg screenshot --lane one -o proof.png
    [[ $(tail -c 36 proof.png) == "$id" ]] || fail_assertion
    reject screenshot --lane one -o proof.png
    TEST_SCREEN="$repo/docs/dashboard.png" sg diff --lane one "$repo/docs/dashboard.png" --region 0,0,10,10 --max-pixels 0 | assert_json '.passed and .comparedPixels==100 and .changedPixels==0'
    sg terminate --lane one dev.simgleis.LaneFixture
    sg release --lane one
    sg status | assert_json '.lanes==[]'
}

exclusive_device_lock() {
    sg up; sg up --lane other
    MODE=block "$binary" install Fixture.app &
    child=$!
    wait_file waiting
    reject release
    sg renew --lane other
    touch unblock
    wait "$child"
    child=''
    sg release
}

two_worktrees() {
    git init -q
    git -c user.name=Simulator -c user.email=test@example.org -c commit.gpgsign=false commit -q --allow-empty -m test
    git worktree add -q --detach second HEAD
    first=$(sg up)
    second=$(cd second && sg up)
    [[ $(field .name "$first") != "$(field .name "$second")" && $(field .udid "$first") != "$(field .udid "$second")" ]] || fail_assertion
    [[ $(cd Fixture.app && sg renew | jq -r .name) == "$(field .name "$first")" ]] || fail_assertion
    (cd second; reject release --lane "$(field .name "$first")"; sg release)
    sg release
}

pool() {
    warm=$(sg pool warm 1 | jq '.lanes[0]')
    sg pool warm 1
    [[ $(field .state "$warm") == idle ]] || fail_assertion
    first=$(sg up --agent a --share)
    id=$(field .udid "$first")
    [[ $id == "$(field .udid "$warm")" ]] || fail_assertion
    sg launch --agent a app -- buyer
    sg release --agent a --pool
    second=$(sg up --agent b)
    [[ $(field .udid "$second") == "$id" && $(field .lease "$first") != "$(field .lease "$second")" ]] || fail_assertion
    assert_json '.shared==false' <<< "$second"
    [[ ! -e devices/$id/role ]] || fail_assertion
    sg pool drain; sg renew --agent b; sg release --agent b --pool
    sg pool drain
    sg status | assert_json '.lanes==[]'
    [[ $(grep -c '^create ' events) == 1 ]] || fail_assertion
}

resource_admission() {
    export SIMGLEIS_MAX_LANES=2
    sg up --agent one
    sg run plan.json
    [[ $(event_order 'create|delete') == 'create create delete create delete' ]] || fail_assertion
    sg up --agent two
    reject up --agent three
    reject run plan.json
    sg release --agent one
    export SIMGLEIS_RESERVE_MB=999999999
    reject up --agent three
    sg status | assert_json '.capacity.free==0'
    sg release --agent two
}

tracked_app_lifetime() {
    local id
    id=$(sg up | jq -er .udid)
    launch_buyer
    sg up --share --ttl 1 | assert_json '.app=="app" and .shared'
    sleep 1.1
    sg status | assert_json '.lanes[0] | .state=="expired" and .app==null'
    # Preflight collection shuts down the expired device. The disk survives, the app process does not.
    sg up --ttl 60 | assert_json '.app==null and .shared==false'
    [[ -f devices/$id/role ]] || fail_assertion
    launch_buyer
    touch "devices/$id/blocked"
    reject --json-errors launch another
    assert_json '.code=="input_repair_required"' <error.log
    [[ -f devices/$id/blocked ]] || fail_assertion
    xcrun simctl shutdown "$id"
    sg up | assert_json '.app==null'
    sg release
}

expiry_and_identity() {
    id=$(sg up --ttl 1 | jq -r .udid)
    sleep 1.1
    reject renew
    sg status | assert_json '.lanes[0].state=="expired"'
    name=devices/$id/name
    cp "$name" original
    echo 'Other device' > "$name"
    reject prune
    [[ -f $name ]] || fail_assertion
    mv original "$name"
    sg prune
    [[ ! -e $name ]] || fail_assertion
}

# Save binary responses directly. Never put PNG bytes in a shell variable.

checkpoints() {
    local src id cp first second
    src=$(sg up --lane original)
    id=$(field .udid "$src")
    sg launch --lane original app -- buyer
    sg tap-id --lane original buyer.open
    MODE=fail_clone reject checkpoint create failed --lane original
    [[ -f devices/$id/booted ]] || fail_assertion
    sg status | assert_json '.lanes | length==1 and .[0].state=="ready"'
    cp=$(sg checkpoint create logged-in --lane original)
    assert_json '.state=="checkpoint" and .controllable==false' <<<"$cp"
    [[ -f devices/$id/booted && ! -f devices/$(field .udid "$cp")/booted ]] || fail_assertion
    sg checkpoint list | assert_json 'length==1 and .[0].name=="logged-in"'
    reject up --lane logged-in
    reject fork logged-in --lane original
    reject fork logged-in --agent stranger --lane stolen
    reject checkpoint delete logged-in --agent stranger
    reject checkpoint delete original
    reject release --pool --lane logged-in
    first=$(sg fork logged-in --lane a)
    second=$(sg fork logged-in --lane b)
    [[ $(field .udid "$first") != "$(field .udid "$second")" && $(field .lease "$first") != "$(field .lease "$second")" ]] || fail_assertion
    reject fork logged-in --lane overlimit
    sg wait buyer.cart --lane a
    rm "devices/$(field .udid "$first")/tap"
    sg wait buyer.open --lane a
    sg wait buyer.cart --lane b
    sg checkpoint delete logged-in
    sg checkpoint list | assert_json 'length==0'
    sg release --lane original
    sg release --lane a
    sg release --lane b
    sg status | assert_json '.lanes | length==0'
}

automatic_cleanup() {
    # Seed overdue records as if the daemon had been offline for a day.
    local dir="$SIMGLEIS_HOME/registry-v1" key lease id role
    mkdir -p "$dir"
    chmod 700 "$dir"
    for role in legacy protected ordinary pool checkpoint partial outsider; do
        key=$(uuidgen); lease=$(uuidgen); id=$(uuidgen)
        mkdir "devices/$id"; echo "simgleis-live-$key" > "devices/$id/name"
        touch "devices/$id/booted"; echo "$id" > "$role.id"
        jq -n --arg key "$key" --arg lease "$lease" --arg id "$id" --arg tree "$PWD" --arg role "$role" '
          {key:$key,name:$role,udid:$id,device:"test",runtime:"test",owner:{worktree:$tree,agent:"default"},
          phase:"ready",lease:$lease,expires:1,ttl:3600,shared:false}
          + (if $role=="legacy" then {} elif $role=="protected" then {retention:"persistent"}
             elif $role=="pool" then {phase:"idle",idle_since:1,retention:"standard"}
             elif $role=="partial" then {phase:"recycling",cleanup_pending:true,retention:"ephemeral"}
             elif $role=="outsider" then {phase:"deleting"}
             elif $role=="checkpoint" then {checkpoint:true,phase:"recycling"}
             else {retention:"standard"} end)' >"$dir/$key.json"
    done
    export SIMGLEIS_DAEMON=1
    sg daemon start
    for role in legacy protected ordinary pool; do
        id=$(<"$role.id")
        local deadline=$((SECONDS+10))
        while [[ -e devices/$id/booted || ( ( $role == pool || $role == ordinary ) && -f devices/$id/name ) ]]; do
            (( SECONDS < deadline )) || fail_assertion
            sleep 0.05
        done
    done
    # A journaled return may resume. A legacy deleting record is not proof of consent.
    local deadline=$((SECONDS+10))
    until sg status | jq -e '(.lanes|length)==5 and any(.lanes[]; .state=="idle") and all(.lanes[]|select(.name=="legacy" or .name=="protected"); .suspended and .retention=="persistent" and .reclaimAt==null)' >/dev/null; do
        (( SECONDS < deadline )) || fail_assertion
        sleep 0.05
    done
    [[ -f devices/$(<outsider.id)/booted ]] || fail_assertion
    grep -q "^erase $(<partial.id)" events
    [[ -f devices/$(<checkpoint.id)/booted ]] || fail_assertion
    sg daemon stop
}

ephemeral_reuse() {
    local first next id i
    reject up --persistent --ephemeral
    first=$(sg up --lane keep --persistent)
    reject up --lane keep --ephemeral
    sg up --lane keep | assert_json '.retention=="persistent" and .reclaimAt==null'
    sg release --lane keep
    first=$(sg up --ephemeral)
    id=$(field .udid "$first")
    launch_buyer
    sg release
    for i in {1..5}; do
        next=$(sg up --ephemeral --agent "agent-$i")
        [[ $(field .udid "$next") == "$id" && $(field .lease "$next") != "$(field .lease "$first")" && ! -f devices/$id/role ]] || fail_assertion
        sg release --agent "agent-$i"
        first=$next
    done
    sg status | assert_json '(.lanes|length)==1 and .lanes[0].state=="idle" and (.lanes[0].reclaimAt-.now|.>1790 and .<=1800)'
    for i in {1..3}; do sg up --ephemeral --lane "temp-$i"; done
    for i in {1..3}; do sg release --lane "temp-$i"; done
    sg status | assert_json '(.lanes|length)==2 and all(.lanes[]; .state=="idle")'
    reject pool warm 3
    sg pool drain
}

periodic_expiry() {
    export SIMGLEIS_DAEMON=1
    local normal temp deadline old
    normal=$(sg up --lane normal --ttl 2)
    temp=$(sg up --lane temporary --ttl 2 --ephemeral)
    assert_json '.reclaimAt==.expires+86400 and .retention=="standard"' <<<"$normal"
    assert_json '.reclaimAt==.expires' <<<"$temp"
    old=$(field .udid "$normal")
    deadline=$((SECONDS+12))
    until [[ ! -e devices/$old/booted ]] && grep -q "^erase $(field .udid "$temp")" events; do
        (( SECONDS < deadline )) || fail_assertion
        sleep 0.1
    done
    sg status | assert_json 'any(.lanes[]; .name=="normal" and .suspended and .state=="expired")'
    sg up --lane normal --ttl 3600 | jq -e --arg id "$old" --arg prior "$(field .lease "$normal")" '.udid==$id and .lease!=$prior and (.suspended|not)'
    sg up --lane another | jq -e --arg id "$(field .udid "$temp")" '.udid==$id and .retention=="standard"'
    sg daemon stop
}

host_admission() {
    export SIMGLEIS_MAX_LANES=1
    local other="$TEST_ROOT/other" a b wins=0
    sg up --lane one >a 2>errA & a=$!
    SIMGLEIS_HOME="$other" sg up --lane two >b 2>errB & b=$!
    if wait "$a"; then wins=$((wins+1)); else grep -q 'no free simulator' errA; fi
    if wait "$b"; then wins=$((wins+1)); else grep -q 'no free simulator' errB; fi
    [[ $wins == 1 && $(grep -c '^create ' events) == 1 ]] || fail_assertion
    sg status | assert_json '.capacity.hostManaged==1 and .capacity.free==0'
    SIMGLEIS_HOME="$other" sg status | assert_json '.capacity.hostManaged==1 and .capacity.free==0'
    SIMGLEIS_HOME="$TEST_ROOT/third" reject run plan.json
    if [[ -s a ]]; then sg release --lane one; else SIMGLEIS_HOME="$other" sg release --lane two; fi
    sg status | assert_json '.capacity.free==1'
}

ephemeral_mcp() {
    export SIMGLEIS_DAEMON=1
    sg mcp >responses <<'JSON'
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"up","arguments":{"retention":"ephemeral"}}}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"up","arguments":{"retention":"other"}}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"launch","arguments":{"bundle":"app","args":["buyer"]}}}
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"observe","arguments":{}}}
JSON
    jq -se 'any(.[]; .id==2 and .result.structuredContent.retention=="ephemeral") and any(.[]; .id==3 and .error.code==-32602) and any(.[]; .id==5 and .result.structuredContent.elements[0].id=="buyer.open")' responses >/dev/null
    sg status | assert_json '(.lanes|length)==1 and .lanes[0].state=="idle"'
    sg daemon stop
}

cleanup_guards() {
    # Expiry while a device operation is running must not close the app.
    local busy wrong
    busy=$(sg up --lane busy --ttl 2 | jq -er .udid)
    wrong=$(sg up --lane wrong --ttl 2 --ephemeral | jq -er .udid)
    cp "devices/$wrong/name" expected
    echo 'Developer phone' >"devices/$wrong/name"
    MODE=block "$binary" install --lane busy Fixture.app &
    child=$!
    wait_file waiting
    sleep 2.1
    # Admission runs a sweep and must skip the in-flight install and the identity mismatch.
    sg up --lane trigger
    [[ -f devices/$busy/booted && -f devices/$wrong/booted ]] || fail_assertion
    ! grep -E '^(shutdown|erase|delete) ' events || fail_assertion
    touch unblock
    wait "$child"
    child=''
    sg status | assert_json 'any(.lanes[]; .name=="busy" and .state=="ready")'
    mv expected "devices/$wrong/name"
    sg up --lane trigger
    [[ -e devices/$busy/booted ]] || fail_assertion
    grep -q "^erase $wrong" events
}
