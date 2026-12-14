#!/usr/bin/env bash
# Explicit, pinned build. Cargo builds never fetch or execute Swift sources.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
rev=4c894dc41e338edc1278c45970b773154310d5eb
source_repo=${SIMGLEIS_SERVE_SIM_SOURCE:-https://github.com/EvanBacon/serve-sim.git}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
git init -q "$tmp/git"
git -C "$tmp/git" fetch -q --depth=1 "$source_repo" "$rev"
test "$(git -C "$tmp/git" rev-parse FETCH_HEAD)" = "$rev"
git -C "$tmp/git" archive "$rev" LICENSE packages/serve-sim/Sources/{SimNative,SimNativeSupport} | tar -xf - -C "$tmp"
pkg=$tmp/packages/serve-sim
native=$pkg/Sources/SimNative
rm "$native/sim-module.swift" "$native/build.sh"
cp "$root/crates/native/swift/Package.swift" "$pkg/"
cp "$root/crates/native/swift/Driver.swift" "$native/"
# Propagate the upstream HID delivery result instead of silently accepting a missing keyboard.
(cd "$pkg" && patch -s -p0 < "$root/crates/native/swift/keyboard.patch")
(cd "$pkg" && patch -s -p0 < "$root/crates/native/swift/startup.patch")
mkdir -p "$pkg/Sources/Companion"
cp "$root/crates/native/swift/Companion.swift" "$pkg/Sources/Companion/"
xcrun swift build --package-path "$pkg" -c release
out=$root/build/native
mkdir -p "$out"
cp "$tmp/LICENSE" "$out/serve-sim.LICENSE"
install -m 755 "$pkg/.build/release/libSimgleisNative.dylib" "$out/libSimgleisNative.dylib"
install -m 755 "$pkg/.build/release/simgleis-native" "$out/simgleis-native"
"$out/simgleis-native" --version
printf 'export PATH="%s:$PATH"\n' "$out"
printf 'export SIMGLEIS_NATIVE_LIB="%s/libSimgleisNative.dylib"\n' "$out"
