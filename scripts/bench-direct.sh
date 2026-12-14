#!/usr/bin/env bash
# Compare only message creation and disposal. No simulator, HID client or input delivery.
set -euo pipefail
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
case ${1:-fixture} in
    fixture)
        kit=$tmp/indigo.so
        cc -std=c11 -O3 -Wall -Wextra -Werror -shared -fPIC crates/native/tests/indigo.c -o "$kit"
        echo "C fixture (no SimulatorKit)"
        ;;
    simulator-kit)
        [[ $(uname -s) == Darwin && $(uname -m) == arm64 ]] || { echo "Requires Apple Silicon macOS" >&2; exit 1; }
        dev=$(xcode-select -p)
        kit=$dev/Library/PrivateFrameworks/SimulatorKit.framework/SimulatorKit
        if [[ ! -f $kit ]]; then kit=$dev/../SharedFrameworks/SimulatorKit.framework/SimulatorKit; fi
        [[ -f $kit ]] || { echo "SimulatorKit unavailable" >&2; exit 1; }
        echo "$kit"
        ;;
    *) echo "usage: $0 [fixture|simulator-kit] [rust-only]" >&2; exit 2 ;;
esac
args=("$kit")
if [[ ${2:-} != rust-only ]]; then
    swiftc -O -emit-library crates/native/tests/Direct.swift -o "$tmp/bridge.dylib"
    args+=("$tmp/bridge.dylib")
fi
cargo run --locked --release -p native --example direct -- "${args[@]}"
