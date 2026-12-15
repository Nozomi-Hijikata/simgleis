#!/usr/bin/env bash
set -euo pipefail

die() { echo "$*" >&2; exit 2; }
case $(uname -s) in
    Darwin) tool=samply; file=profile.json.gz ;;
    Linux) tool=perf; file=perf.data ;;
    *) die 'Profiling requires macOS or Linux.' ;;
esac
command -v "$tool" >/dev/null || die "Missing $tool. See docs/performance.md for installation."

case $1 in
    report)
        path=$2/$file
        [[ -s $path ]] || die "No $tool profile at $path"
        if [[ $tool == perf ]]; then exec perf report --stdio -i "$path"; fi
        exec samply load "$path" ;;
    record) shift ;;
    *) die 'Expected record or report' ;;
esac

hz=${SIMGLEIS_PROFILE_HZ:-997}
[[ $hz =~ ^[1-9][0-9]{0,3}$ ]] || die 'SIMGLEIS_PROFILE_HZ must be between 1 and 9999'
if [[ $tool == perf && $1 == bench ]]; then
    cargo build --locked --profile profiling --target-dir target --features simgleis/test-driver
else
    cargo build --locked --profile profiling --target-dir target
fi
mkdir -p build
dir=$(mktemp -d build/profile.XXXXXXXX)
path=$dir/$file
echo "Recording with $tool at $hz Hz into $path" >&2
if [[ $1 == bench ]]; then
    (( $# <= 3 )) || die 'Expected just profile bench [devices] [samples]'
    export SIMGLEIS_PROFILE_BENCH=1
    set -- bash scripts/bench.sh "${2:-2}" "${3:-20}"
else
    if [[ $1 == dashboard ]]; then export SIMGLEIS_DAEMON=0; fi
    set -- target/profiling/simgleis "$@"
fi
rc=0
if [[ $tool == perf ]]; then
    perf record --event cpu-clock:u --freq "$hz" --call-graph dwarf --output "$path" -- "$@" || rc=$?
    # Virtualized kernels can return success with a header and no samples.
    if ! perf script -i "$path" -F comm | awk 'NF { seen=1 } END { exit !seen }'; then
        die 'No perf samples. Check profiling permissions and try a longer workload.'
    fi
else
    samply record --save-only --rate "$hz" --output "$path" "$@" || rc=$?
fi
[[ -s $path ]] || die "$tool did not create a profile"
echo "Inspect with just profile-report $dir" >&2
exit "$rc"
