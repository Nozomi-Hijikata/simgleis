#!/usr/bin/env bash

demo_lifecycle() {
    bin=$binary app=Fixture.app bundle=dev.simgleis.LaneFixture
    runtime=$(jq -r .runtime plan.json)
    device=$(jq -r .deviceType plan.json)
    view_only=false jobs=2 devices=5
    expect_exit 2 bash -c 'source "$1"; bin=$2; devices=5 device=test runtime=test; check_capacity' _ "$repo/scripts/demo.sh" "$binary"
    [[ ! -e events ]] || fail_assertion
    devices=4
    check_capacity
    interactive_demo >server.log &
    child=$!
    read_url
    sg status | assert_json '(.lanes|length)==4'
    stop_child 143
    sg status | assert_json '.lanes==[]'
}

plan_generation() {
    device_json='{"runtimes":[{"identifier":"com.iOS-18-9","version":"18.9"},{"identifier":"com.iOS-18-10","version":"18.10"}],"devicetypes":[{"identifier":"com.iPhone-16"}]}'
    [[ $(select_device '' '' <<< "$device_json") == $'com.iOS-18-10\tcom.iPhone-16' ]] || fail_assertion
    for stress in false true; do
        demo_plan ios phone "$stress" | jq '.app="Fixture.app"' >plan.json
        sg check plan.json
        jq -e --argjson stress "$stress" '[.lanes[].steps[-3].waitFor] ==
            (if $stress then ["buyer.count.30","seller.count.35"] else ["buyer.count.1","seller.count.1"] end)' plan.json
    done
}
