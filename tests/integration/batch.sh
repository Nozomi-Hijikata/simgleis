#!/usr/bin/env bash

parallel() {
    MODE=overlap sg run plan.json
    report 'map(.name)==["buyer","seller"] and .[0].udid!=.[1].udid and all(.[];.cleanup=="passed")'
    bash "$checker" runs/*/report.json --require-overlap
    for i in 0 1; do
        path=$(jq -r ".lanes[$i].screenshots[0]" runs/*/report.json)
        [[ $(tail -c 36 runs/*/"$path") == "$(jq -r ".lanes[$i].udid" runs/*/report.json)" ]] || fail_assertion
    done
    files=(devices/*/name)
    [[ ${#files[@]} == 1 ]] || fail_assertion
    jq '.lanes[0].screenshots=["../escape.png"]' runs/*/report.json >bad.json
    expect_exit 2 bash "$checker" bad.json
    jq '.lanes[0].udid=.lanes[1].udid | .lanes[].screenshots=[]' runs/*/report.json >duplicate.json
    expect_exit 1 bash "$checker" duplicate.json
}

bounded_screenshot_only() {
    export MODE=no_driver
    save_plan '.lanes+=[{name:"third"}] | .lanes[].steps=[{screenshot:"test"}]'
    sg run plan.json -j 1
    bash "$checker" runs/*/report.json
    expect_exit 1 bash "$checker" runs/*/report.json --require-overlap
    [[ $(event_order 'create|delete') == 'create delete create delete create delete' ]] || fail_assertion
}

preflight() {
    MODE=missing reject run plan.json
    reject run plan.json -j 0
    for step in '{"tap":[-1,0]}' '{"unknown":true}' '{"screenshot":"../escape"}' \
        '{"tap":[0,0],"waitFor":"x"}' '{"screenshot":"cart"}'; do
        save_plan --argjson step "$step" '.lanes[0].steps[0]=$step'
        reject run plan.json
    done
    [[ ! -e events ]] || fail_assertion
}

slim_profile() {
    ln -s "$repo/tests/support/fake.sh" simslim
    save_plan '.slimProfile="profile.json"|.requires=["push","storekit"]'
    reject run plan.json
    [[ ! -e events ]] || fail_assertion
    echo '{"name":"test"}' >profile.json
    sg run plan.json
    for id in $(jq -r '.lanes[].udid' runs/*/report.json); do
        [[ $(awk -v id="$id" '$2==id {print $1}' events | sed -n '4,7p' | paste -sd ' ' -) == 'on verify doctor install' ]] || fail_assertion
    done
}

wrong_target() {
    MODE=wrong expect_exit 1 sg run plan.json
    [[ -z $(event_order '^(tap|ax)$') ]] || fail_assertion
    report 'all(.[];.cleanup=="passed")'
}

uncertain_tap() {
    MODE=uncertain expect_exit 1 sg run plan.json
    [[ $(grep -c '^tap ' events) == 2 ]] || fail_assertion
    report 'all(.[];.error.step==2)'
}

recovery() {
    MODE=fail expect_exit 1 sg run plan.json
    expect_exit 1 bash "$checker" runs/*/report.json
    report '.[1].status=="passed" and .[0].cleanupError and .[0].error'
    name=devices/$(jq -r '.lanes[0].udid' runs/*/report.json)/name
    cp "$name" original
    echo 'someone else' >"$name"
    expect_exit 1 sg cleanup runs/*
    [[ $(<"$name") == 'someone else' ]] || fail_assertion
    mv original "$name"
    sg cleanup runs/*
    sg cleanup runs/*
    [[ ! -e $name ]] || fail_assertion
}

cancel() {
    MODE=interrupt "$binary" run plan.json -j 1 &
    child=$!
    wait_file waiting
    sg status | assert_json '.capacity.batch==1'
    reject cleanup runs/*
    stop_child 130
    report 'map(.status)==["cancelled","cancelled"] and .[0].cleanup=="passed" and .[1].udid==null'
}

synchronized() {
    export MODE=no_driver
    save_plan '.lanes[0].steps=[{"await":"ready"},{"screenshot":"buyer"},{"signal":"done"},{"barrier":"end"}]
        | .lanes[1].steps=[{"screenshot":"seller"},{"signal":"ready"},{"await":"done"},{"barrier":"end"}]
        | .lanes=[{"name":"extra","steps":[{"screenshot":"later"}]}]+.lanes'
    sg check plan.json
    reject run plan.json -j 1
    SIMGLEIS_MAX_LANES=1 reject run plan.json -j 2
    [[ ! -e events ]] || fail_assertion
    sg run plan.json -j 2
    report 'map(.name)==["extra","buyer","seller"] and all(.[];.status=="passed" and .cleanup=="passed")'
    local seller
    seller=$(jq -r '.lanes[2].udid' runs/*/report.json)
    [[ $(awk '$1=="io"{print $2;exit}' events) == "$seller" ]] || fail_assertion
}

peer_failure() {
    save_plan '.lanes[0].steps=[{"barrier":"start"},{"tap":[0.5,0.5]},{"signal":"never"}]
       | .lanes[1].steps=[{"barrier":"start"},{"await":"never"},{"screenshot":"forbidden"}]'
    MODE=uncertain expect_exit 1 sg run plan.json
    report '.[0].status=="failed" and .[1].status=="cancelled" and .[1].error.code=="peer_failed" and all(.[];.cleanup=="passed")'
    [[ -z $(event_order '^io$') ]] || fail_assertion
}
