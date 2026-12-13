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
