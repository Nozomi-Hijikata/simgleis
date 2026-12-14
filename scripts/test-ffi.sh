#!/usr/bin/env bash
# Exercise both native transports without Xcode or a running simulator.
set -euo pipefail
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
unset TEST_ROOT MODE
export PATH="$tmp:$PATH"
case ${1:-c} in
    c|bench)
        flags=(-std=c11 -O3 -Wall -Wextra -Werror -pthread -Icrates/native/include crates/native/tests/peer.c)
        export SIMGLEIS_NATIVE_LIB="$tmp/libpeer.so"
        cc "${flags[@]}" -shared -fPIC -o "$SIMGLEIS_NATIVE_LIB"
        cc "${flags[@]}" -DIPC -o "$tmp/simgleis-native"
        if [[ ${1:-} == bench ]]; then
            cargo test --locked --release -p native --test abi transport -- --ignored --nocapture
        else
            cargo test --locked -p native --test abi faults -- --ignored
        fi
        ;;
    swift|swift-bench)
        mkdir -p "$tmp/Sources/"{SimNativeSupport,SimNative,Companion}
        touch "$tmp/Sources/SimNativeSupport/Fixture.swift"
        cp crates/native/swift/Package.swift "$tmp/"
        cp crates/native/swift/Companion.swift "$tmp/Sources/Companion/"
        cp crates/native/{swift/Driver,tests/Simulator}.swift "$tmp/Sources/SimNative/"
        swift build --package-path "$tmp" -c release -Xswiftc -DSIMGLEIS_TEST_DOUBLE
        export PATH="$tmp/.build/release:$PATH"
        ext=so
        if [[ $(uname) == Darwin ]]; then ext=dylib; fi
        export SIMGLEIS_NATIVE_LIB="$tmp/.build/release/libSimgleisNative.$ext"
        simgleis-native --version
        if [[ $1 == swift-bench ]]; then
            cargo test --locked --release -p native --test abi async_ax -- --ignored --nocapture
        else
            cargo test --locked -p native --test abi swift -- --ignored --nocapture
        fi
        ;;
    *) echo "usage: $0 [c|bench|swift|swift-bench]" >&2; exit 2 ;;
esac
