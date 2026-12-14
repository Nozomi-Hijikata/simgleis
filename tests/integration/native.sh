#!/usr/bin/env bash
use_native() {
    export SIMGLEIS_DRIVER=native
    unset SIMGLEIS_TAP_MS
    rm serve-sim
    ln -s "$repo/tests/support/native.sh" simgleis-native
}

persistent_control() {
    use_native
    export SIMGLEIS_DAEMON=1
    sg up; launch_buyer
    sg inspect | grep -q buyer.open
    SIMGLEIS_DRIVER=serve-sim reject inspect
    grep -q 'driver mismatch' error.log
    sg tap-id buyer.open --wait-for buyer.cart --observe | grep -q buyer.cart
    sg swipe .5 .8 .5 .2
    printf 'hello test\n' | sg type --stdin
    [[ $(event_order '^(native-.*|touch|type)$') == 'native-control touch touch type' ]] || fail_assertion
    sg release
    source "$repo/tests/integration/input.sh"
    mcp_session
    sg daemon stop
}

no_replay() {
    use_native
    sg up; launch_buyer
    MODE=wrong reject tap .5 .5
    MODE=uncertain reject tap .5 .5
    sg wait buyer.cart
    [[ $(grep -c '^touch ' events) == 1 ]] || fail_assertion
    sg release
}

parallel_batch() {
    use_native
    sg run plan.json -j 2
    [[ $(grep -c '^native-control ' events) == 2 && $(grep -c '^touch ' events) == 2 ]] || fail_assertion
}
