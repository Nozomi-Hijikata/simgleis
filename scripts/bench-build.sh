#!/usr/bin/env bash
set -euo pipefail
mkdir -p build
dir=$(mktemp -d "$PWD/build/profiles.XXXXXXXX")
trap 'rm -rf "$dir/target"' EXIT
for variant in baseline stripped thin single; do
    export CARGO_TARGET_DIR="$dir/target/$variant"
    export CARGO_PROFILE_RELEASE_STRIP=symbols CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
    case $variant in
        baseline) export CARGO_PROFILE_RELEASE_STRIP=debuginfo ;;
        thin) export CARGO_PROFILE_RELEASE_LTO=thin ;;
        single) export CARGO_PROFILE_RELEASE_LTO=thin CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 ;;
    esac
    start=$SECONDS
    cargo build --release --locked
    printf '%s\t%d\t%d\n' "$variant" "$((SECONDS-start))" "$(wc -c < "$CARGO_TARGET_DIR/release/simgleis")" | tee -a "$dir/results.tsv"
done
echo "Profile, elapsed seconds and bytes in $dir/results.tsv"
