#!/usr/bin/env bash

helper_lifetime() {
    first=$(sg up)
    endpoint="$SIMGLEIS_HOME/registry-v1/logs-$(field .udid "$first")/endpoint"
    launch_buyer
    sg screenshot
    [[ ! -e $endpoint ]] || fail_assertion
    MODE=wrong reject inspect
    [[ ! -e $endpoint ]] || fail_assertion
    sg inspect
    [[ $(jq -r .lease "$endpoint") == "$(field .lease "$first")" ]] || fail_assertion
    new=$(sg up --share)
    sg inspect
    [[ $(jq -r .lease "$endpoint") == "$(field .lease "$new")" ]] || fail_assertion
    MODE=uncertain reject tap .5 .5
    sg wait buyer.cart
    [[ $(grep -c '^tap ' events) == 1 && $(grep -c '^helper ' events) == 3 ]] || fail_assertion
    sg release --pool
    [[ ! -e $endpoint ]] || fail_assertion
}

idle_helper_expires() {
    id=$(sg up --ttl 2 | jq -r .udid)
    launch_buyer
    sg inspect
    dir=$SIMGLEIS_HOME/registry-v1
    endpoint=$dir/logs-$id/endpoint
    [[ -e $endpoint ]] || fail_assertion
    until [[ ! -e $endpoint ]]; do ((SECONDS < 6)) || fail_assertion; sleep 0.05; done
    reject inspect
    sg release
}

verified_tap() {
    sg up; launch_buyer
    sg tap-id buyer.open --wait-for buyer.cart
    [[ $(event_order '^(helper|ax|tap)$') == 'helper ax tap ax' ]] || fail_assertion
    sg release
    sg up; launch_buyer
    MODE=broken-ax reject tap .5 .5 --wait-for buyer.cart
    [[ $(grep -c '^tap ' events) == 2 ]] || fail_assertion
    sg release
}

element_tap() {
    sg up; launch_buyer
    sg inspect --id buyer.open | assert_json '.screen.width==400 and (.elements|length)==1 and .elements[0].id=="buyer.open"'
    sg inspect --id buyer | assert_json '.elements==[]'
    MODE=ambiguous sg inspect --id buyer.open | assert_json '(.elements|length)==2'
    reject inspect --id ""
    reject tap-id seller.open
    MODE=disabled reject tap-id buyer.open
    MODE=ambiguous reject tap-id buyer.open
    sg tap-id buyer.open
    sg wait buyer.cart
    [[ $(grep -c '^tap ' events) == 1 ]] || fail_assertion
    sg release
}

helper_port_retry() {
    sg up
    launch_buyer
    MODE=port_collision sg inspect | grep -q buyer.open
    [[ $(grep -c '^helper ' events) == 2 ]] || fail_assertion
    sg release
}

agent_session() {
    sg up; launch_buyer
    reject --json-errors wait missing --timeout-ms 50
    assert_json '.code=="timeout" and (.mayHaveApplied|not)' <error.log
    reject wait missing --timeout-ms 0
    sg wait --stable --observe | assert_json '.elements[0].id=="buyer.open"'
    before=$(grep -c '^ax ' events)
    sg wait buyer.open --enabled --observe | assert_json '.elements[0].ref and .state'
    [[ $(grep -c '^ax ' events) == $((before+1)) ]] || fail_assertion
    sg observe >before.json
    sg observe --since before.json | assert_json '.added==[] and .removed==[]'
    sg tap-id buyer.open --wait --record steps.jsonl
    assert_json '.changes.added==["buyer.cart"] and .changes.removed==["buyer.open"]' < steps.jsonl
    sg observe --since before.json | assert_json '.added[0].id=="buyer.cart" and .removed[0].id=="buyer.open"'
    reject tap-id buyer.open --on-error evidence
    [[ -s evidence/screen.png ]] || fail_assertion
    assert_json '.operation=="tap-id"' < evidence/failure.json
    sg release
    sg up; launch_buyer
    cp steps.jsonl bad.jsonl
    echo '{}' >> bad.jsonl
    reject replay bad.jsonl
    sg wait buyer.open
    sg replay steps.jsonl | assert_json '.completed==1'
    sg wait buyer.cart
    [[ $(grep -c '^tap ' events) == 2 ]] || fail_assertion
    sg release
}

observe_change() {
    id=$(sg up | jq -r .udid)
    launch_buyer
    sg wait --changed --observe >changed.json &
    child=$!
    until grep -q '^ax ' events; do ((SECONDS < 8)) || fail_assertion; sleep 0.05; done
    touch "devices/$id/tap"
    wait "$child"
    child=''
    assert_json '.elements[0].id=="buyer.cart"' <changed.json
    sg release
}

renew_watch() {
    sg up --ttl 3
    "$binary" renew --watch &
    child=$!
    sleep 4
    sg renew | assert_json '.state=="ready"'
    stop_child 130
    sg release
}

recording_safety() {
    sg up; launch_buyer
    reject tap .5 .5 --wait --wait-for buyer.cart
    reject wait buyer.cart --stable
    reject tap .5 .5 --record missing-dir/steps
    [[ $(grep -c '^tap ' events || :) == 0 ]] || fail_assertion
    mkdir previous
    printf 'keep' > previous/failure.json
    reject tap-id absent --on-error previous
    [[ $(<previous/failure.json) == keep ]] || fail_assertion
    MODE=uncertain reject tap .5 .5 --record steps
    [[ ! -s steps ]] || fail_assertion
    sg wait buyer.cart
    [[ $(grep -c '^tap ' events) == 1 ]] || fail_assertion
    sg release
}

semantic_session() {
    sg up; launch_buyer
    sg wait buyer.open --enabled
    MODE=ambiguous reject --json-errors wait buyer.open --actionable --timeout-ms 300
    assert_json '.code=="timeout"' <error.log
    sg wait buyer.open --actionable --observe | assert_json '.elements[0].id=="buyer.open"'
    reject wait buyer.open --actionable --gone
    compact=$(sg observe --compact)
    ref=$(field '.elements[0].ref' "$compact")
    state=$(field .state "$compact")
    MODE=ambiguous sg observe --compact | assert_json '(.elements|length)==2 and all(.elements[]; .idMatches==2) and .elements[0].ref!=.elements[1].ref'
    MODE=disabled sg observe --compact | assert_json '.elements==[]'
    result=$(sg tap "$ref" --wait-for buyer.cart --observe --changes)
    assert_json '.changes.added==[{"id":"buyer.cart","count":1}] and .changes.removed==[{"id":"buyer.open","count":1}]' <<< "$result"
    assert_json '.changed and .graphSaved and .elements[0].id=="buyer.cart"' <<< "$result"
    destination=$(field .state "$result")
    sg wait buyer.open --gone
    reject --json-errors tap "$ref"
    assert_json '.code=="stale_reference" and (.mayHaveApplied|not)' <error.log
    [[ $(grep -c '^tap ' events) == 1 ]] || fail_assertion
    sg graph | assert_json ".edges[0].from==\"$state\" and .edges[0].to==\"$destination\" and .edges[0].action==\"tap\""
    sg swipe .5 .8 .5 .2 --observe | assert_json '.graphSaved'
    printf 'hello test\n' | sg type --stdin --observe | assert_json '.graphSaved'
    sg resume | assert_json '.observation.elements[0].id=="buyer.cart" and ((.graph.edges|length)==3 ) and all(.graph.edges[]|select(.action!="tap"); .from==.to)'
    sg release
    sg up; launch_buyer
    reject --json-errors tap "$ref"
    assert_json '.code=="stale_reference"' <error.log
    sg graph | assert_json '.edges==[]'
    sg release
}

mcp_session() {
    sg up; launch_buyer
    sg mcp > replies <<'JSON'
{"jsonrpc":"2.0","id":1,"method":"initialize"}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"wait","arguments":{"condition":"actionable","id":"buyer.open","observe":true,"timeoutMs":5000}}}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"wait","arguments":{"condition":"gone","id":"buyer.cart"}}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"wait","arguments":{"condition":"stable","observe":"true"}}}
JSON
    jq -se 'sort_by(.id) | .[1].result.structuredContent.elements[0].id=="buyer.open" and .[2].result.structuredContent=={"ok":true} and .[3].error.code==-32602' replies >/dev/null
    sg mcp > replies <<'JSON'
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/list"}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"observe"}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"tap_id","arguments":{"id":"buyer.open","waitFor":"buyer.cart"}}}
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"tap_id","arguments":{"id":"buyer.open"}}}
{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"release"}}
JSON
    jq -se 'sort_by(.id) | length==6 and .[0].result.protocolVersion=="2025-11-25" and (.[1].result.tools|length)==14 and
       (.[2].result.structuredContent == (.[2].result.content[0].text|fromjson)) and
       .[2].result.structuredContent.elements[0].id=="buyer.open" and
       (.[3].result.content[0].text|fromjson|.elements[0].id)=="buyer.cart" and
       .[4].result.isError and .[4].result.structuredContent.mayHaveApplied==false and (.[4].result.content[0].text|fromjson|.code)=="target_unavailable" and
       .[5].error.code==-32602' replies || { cat replies >&2; fail_assertion; }
    sg release
    sg up; launch_buyer
    sg mcp > replies <<'JSON'
{"jsonrpc":"2.0","id":1,"method":"initialize"}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"tap_id","arguments":{"id":"buyer.open","waitChanged":true,"waitFor":"buyer.cart"}}}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"tap_id","arguments":{"id":"buyer.open","waitChanged":true,"changes":true}}}
JSON
    jq -se 'sort_by(.id) | .[1].error.code==-32602 and .[2].result.structuredContent.changes.removed[0].id=="buyer.open" and .[2].result.structuredContent.changed and .[2].result.structuredContent.elements[0].id=="buyer.cart"' replies >/dev/null
    sg release
}

mcp_discovery() {
    sg mcp > replies <<'JSON'
{"jsonrpc":"2.0","id":0,"method":"resources/list"}
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"resources/read","params":{"uri":"file:///unknown"}}
{"jsonrpc":"2.0","id":3,"method":"resources/templates/list"}
{"jsonrpc":"2.0","id":4,"method":"prompts/get","params":{"name":"verify_tap","arguments":{"target":"buyer.open"}}}
{"jsonrpc":"2.0","id":5,"method":"prompts/get","params":{"name":"verify_tap","arguments":{"target":"buyer.open","expected":"buyer.cart"}}}
{"jsonrpc":"2.0","id":6,"method":"prompts/get","params":{"name":"recover_lane"}}
{"jsonrpc":"2.0","id":7,"method":"prompts/get","params":{"name":"unknown"}}
{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"wait","arguments":{"condition":"stable","id":"a"}}}
{"jsonrpc":"2.0","id":9,"method":"ping"}
JSON
    jq -se 'length==10 and .[0].error.code==-32002 and
      (.[1].result.capabilities|keys)==["prompts","resources","tools"] and
      (.[1].result.instructions|contains("status")) and
      .[2].error.code==-32002 and .[3].result.resourceTemplates==[] and
      .[4].error.code==-32602 and
      (.[5].result.messages[0].content.text|contains("buyer.open") and contains("buyer.cart")) and
      .[6].result.messages[0].role=="user" and .[7].error.code==-32602 and
      .[8].error.code==-32602 and .[9].result=={}' replies || fail_assertion
    [[ ! -e "$SIMGLEIS_HOME/registry-v1" ]] || fail_assertion

    sg up
    sg mcp > legacy <<'JSON'
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"renew"}}
JSON
    jq -se '.[0].result.protocolVersion=="2025-03-26" and
      (.[1].result | has("structuredContent")|not) and .[1].result.isError==false and
      .[1].result.content[0].type=="text"' legacy || fail_assertion
    sg release
}

mcp_app_lifecycle() {
    local uid
    config=$(sg up)
    uid=$(field .udid "$config")
    device=$(field .device "$config")
    runtime=$(field .runtime "$config")
    sg mcp >replies <<JSON
{"jsonrpc":"2.0","id":1,"method":"initialize"}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"up","arguments":{"device":"$device","runtime":"$runtime","ttlSeconds":600}}}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"up","arguments":{"ttlSeconds":0}}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"up","arguments":{"runtime":"unavailable"}}}
JSON
    jq -se --arg uid "$uid" 'sort_by(.id) | .[1].result.structuredContent.udid==$uid and (.[1].result.structuredContent.expires-now|.>550 and .<=600) and .[2].error.code==-32602 and .[3].result.isError' replies >/dev/null
    touch "devices/$uid/blocked"
    mkdir -p nested/Fake.app
    ln -s /tmp Outside.app
    sg mcp > replies <<'JSON'
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"install","arguments":{"app":"Outside.app"}}}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"install","arguments":{"app":"nested/Fake.app"}}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"launch","arguments":{"bundle":"--help"}}}
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"launch","arguments":{"bundle":"dev.example","args":[false]}}}
{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"launch","arguments":{"bundle":"dev.example","args":["--scenario","buyer"]}}}
{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"observe"}}
JSON
    jq -se 'sort_by(.id) | length==7 and .[1].error.code==-32602 and .[2].result.structuredContent.ok and
        .[3].error.code==-32602 and .[4].error.code==-32602 and .[5].result.structuredContent.bundle=="dev.example" and
        .[6].result.structuredContent.elements[0].id=="buyer.open"' replies || { cat replies; fail_assertion; }
    [[ $(event_order '^(install|repair|launch)$') == 'install repair launch' ]] || fail_assertion
    touch "devices/$uid/blocked"
    reject --json-errors launch dev.example
    assert_json '.code=="input_repair_required" and .mayHaveApplied==false' <error.log
    MODE=repair_failure reject launch --repair-input dev.example
    [[ $(event_order '^(repair|launch)$') == 'repair launch repair' ]] || fail_assertion
    sg launch --repair-input dev.example -- --scenario buyer
    sg launch dev.example -- --scenario buyer
    [[ $(event_order '^(repair|launch)$') == 'repair launch repair repair launch launch' ]] || fail_assertion
    sg release
}

daemon_session() {
    export SIMGLEIS_DAEMON=1
    [[ $(sg daemon status) == stopped ]] || fail_assertion
    sg up
    local pid
    pid=$(sg daemon status)
    [[ $pid == running* && $(sg daemon start) == "$pid" ]] || fail_assertion
    launch_buyer
    sg observe --compact | assert_json '.elements[0].id=="buyer.open"'
    reject renew --agent stranger --lane "$(sg status | jq -r '.lanes[0].name')"
    sg daemon restart
    [[ $(sg daemon status) != "$pid" ]] || fail_assertion
    sg tap-id buyer.open --observe --wait-for buyer.cart | assert_json '.elements[0].id=="buyer.cart"'
    [[ $(grep -c '^tap ' events) == 1 ]] || fail_assertion
    sg daemon stop
    sg daemon logs
    [[ $(sg daemon status) == stopped ]] || fail_assertion
    SIMGLEIS_DAEMON=0 sg release
    mcp_session
    sg daemon stop
}

daemon_interrupt_wait() {
    export SIMGLEIS_DAEMON=1
    sg up; launch_buyer
    local client deadline rc
    for client in cli mcp; do
        : >events
        if [[ $client == cli ]]; then
            "$binary" --json-errors wait missing --observe >output.log 2>error.log &
        else
            "$binary" mcp >replies <<'JSON' &
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"wait","arguments":{"condition":"present","id":"missing","observe":true}}}
JSON
        fi
        child=$!
        deadline=$((SECONDS+6))
        until grep -q '^ax ' events; do ((SECONDS < deadline)) || fail_assertion; sleep 0.025; done
        sg daemon stop
        rc=0
        wait "$child" || rc=$?
        child=''
        if [[ $client == cli ]]; then
            [[ $rc == 2 && ! -s output.log ]] || fail_assertion
            assert_json '.message=="wait interrupted" and .mayHaveApplied==false' <error.log
        else
            [[ $rc == 0 ]] || fail_assertion
            jq -se '.[1].result | .isError and .structuredContent.message=="wait interrupted" and .structuredContent.mayHaveApplied==false' replies >/dev/null
        fi
    done
    SIMGLEIS_DAEMON=0 sg release
}

mcp_cancel() {
    export SIMGLEIS_DAEMON=1
    sg up; launch_buyer
    sg up --lane other
    mkfifo requests
    "$binary" mcp <requests >replies &
    child=$!
    exec 3>requests
    cat >&3 <<'JSON'
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"wait","arguments":{"condition":"present","id":"missing"}}}
JSON
    local deadline=$((SECONDS+6))
    until grep -q '^ax ' events; do ((SECONDS < deadline)) || fail_assertion; sleep 0.025; done
    echo '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"renew","arguments":{"lane":"other"}}}' >&3
    until grep -q '"id":3' replies; do ((SECONDS < deadline)) || fail_assertion; sleep 0.025; done
    echo '{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":2}}' >&3
    exec 3>&-
    wait "$child"
    child=''
    jq -se 'length==2 and .[1].id==3 and .[1].result.isError==false' replies >/dev/null
    sg release; sg release --lane other
    sg daemon stop
}

mcp_observe_barrier() {
    export SIMGLEIS_DAEMON=1
    sg up; launch_buyer
    state=$(sg observe --compact | jq -er .state)
    sg mcp >replies <<JSON
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"observe"}}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"observe","arguments":{"ifState":"$state"}}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"tap_id","arguments":{"id":"buyer.open","waitFor":"buyer.cart"}}}
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"observe","arguments":{"ifState":"$state"}}}
{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"observe","arguments":{"ifState":"bad"}}}
{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"observe","arguments":{"query":"CART"}}}
{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"observe","arguments":{"query":"missing"}}}
{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"observe","arguments":{"query":"missing","ifState":"$state"}}}
JSON
    jq -se --arg state "$state" 'sort_by(.id) | .[2].result.structuredContent=={"state":$state,"unchanged":true} and
        (.[2].result.content[0].text|fromjson)==.[2].result.structuredContent and .[5].error.code==-32602 and .[1].result.structuredContent.elements[0].id=="buyer.open" and .[4].result.structuredContent.elements[0].id=="buyer.cart"' replies >/dev/null
    jq -se 'sort_by(.id) | .[6].result.structuredContent.elements==.[4].result.structuredContent.elements and
       .[7].result.structuredContent.elements==[] and .[7].result.structuredContent.totalElements==1 and
       .[7].result.structuredContent.state==.[4].result.structuredContent.state and .[8].error.code==-32602' replies >/dev/null
    [[ $(event_order '^(ax|tap)$') == 'ax ax ax tap ax ax' ]] || fail_assertion
    sg stats | assert_json 'any(.operations[]; .origin=="mcp" and .operation=="observe" and .count==2)'
    sg release
}

daemon_start_race() {
    export SIMGLEIS_DAEMON=1
    local i
    local -a jobs
    for i in 1 2 3 4; do
        sg daemon start >"runtime-$i" &
        jobs[$i]=$!
    done
    for i in 1 2 3 4; do wait "${jobs[$i]}"; done
    [[ $(sort -u runtime-* | wc -l) -eq 1 ]] || fail_assertion
    SIMGLEIS_MAX_LANES=7 sg status | assert_json '.capacity.maximum==7'
    sg status | assert_json '.capacity.maximum==4'
    sg daemon stop
}

sequence() {
    sg up
    launch_buyer
    echo '[{"tapId":"buyer.open"},{"tap":[2,0]}]' > steps.json
    reject sequence steps.json
    ! grep -q '^tap ' events || fail_assertion
    echo '[{"type":"hello test"},{"swipe":[0,0,1,1]},{"tapId":"buyer.open"},{"waitFor":"buyer.cart"},{"observe":true}]' >steps.json
    sg sequence steps.json | assert_json '.completed==5 and .observation.elements[0].id=="buyer.cart"'
    [[ $(grep -c '^ax ' events) == 2 ]] || fail_assertion
    echo '[{"tapId":"missing"},{"tap":[0.5,0.5]}]' >steps.json
    reject sequence steps.json
    grep -q 'step 1 after 0 completed' error.log
    [[ $(grep -c '^tap ' events) == 1 ]] || fail_assertion
    sg mcp > replies <<'JSON'
{"jsonrpc":"2.0","id":1,"method":"initialize"}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"sequence","arguments":{"steps":[{"waitFor":"buyer.cart"},{"observe":true}]}}}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"sequence","arguments":{"steps":[{"observe":true},{"tapId":"bad"}]}}}
JSON
    jq -se 'sort_by(.id) | .[1].result.structuredContent.completed==2 and .[2].error.code==-32602' replies || fail_assertion
    sg release
}

driver_selection() {
    export SIMGLEIS_DAEMON=1
    sg up
    for mode in native-ipc native-ffi invalid; do
        SIMGLEIS_DRIVER=$mode reject tap 0.5 0.5
        grep -q SIMGLEIS_DRIVER error.log
    done
    SIMGLEIS_DRIVER=native reject tap 0.5 0.5
    grep -q 'driver mismatch' error.log
    ! grep -q '^tap ' events || fail_assertion
    sg release
    sg daemon stop
}
