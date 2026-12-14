#!/usr/bin/env bash
use_native() {
    export SIMGLEIS_DRIVER=native-ipc
    unset SIMGLEIS_TAP_MS
    rm serve-sim
    if [[ ${TEST_FFI:-0} == 1 ]]; then
        export SIMGLEIS_DRIVER=native SIMGLEIS_NATIVE_LIB="$TEST_ROOT/libpeer.so"
        cc -std=c11 -Wall -Wextra -Werror -shared -fPIC -pthread -I"$repo/crates/native/include" \
            "$repo/crates/native/tests/peer.c" -o "$SIMGLEIS_NATIVE_LIB"
    else
        ln -s "$repo/tests/support/native.sh" simgleis-native
    fi
}

persistent_control() {
    use_native
    export SIMGLEIS_DAEMON=1
    sg up; launch_buyer
    sg inspect | grep -q buyer.open
    if [[ ${TEST_FFI:-0} == 1 ]]; then
        SIMGLEIS_DRIVER=native-ffi sg inspect | grep -q buyer.open
        SIMGLEIS_DRIVER=native-ipc reject inspect
    fi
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
    if [[ ${TEST_FFI:-0} == 1 ]]; then
        MODE=bad-abi reject inspect
        grep -q 'unsupported native ABI' error.log
        SIMGLEIS_NATIVE_LIB=relative reject inspect
        grep -q 'must be absolute' error.log
    fi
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

ffi_control() { TEST_FFI=1 persistent_control; }
ffi_no_replay() { TEST_FFI=1 no_replay; }
ffi_batch() { TEST_FFI=1 parallel_batch; }
