#!/usr/bin/env bash
# The functions are also exercised by the simulator doubles.
set -euo pipefail
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
build="$root/build"
app="$build/LaneFixture.app"
bin="$root/target/release/simgleis"

build_cli() {
    if [[ ${SIMGLEIS_PROFILE_BENCH:-0} == 1 ]]; then
        bin="$root/target/profiling/simgleis"
        [[ -x $bin ]] || die "Missing profiling binary"
    else
        cargo build --locked --release --target-dir "$root/target"
    fi
}

die() { echo "$*" >&2; exit 2; }

select_device() {
    jq -er --arg runtime "$1" --arg device "$2" '
        .devicetypes as $all |
        [.runtimes[] | select(.isAvailable != false and (.identifier | contains(".iOS-"))
          and ($runtime == "" or .identifier == $runtime))
          | .parts = (.version | split(".") | map(tonumber)) | select(.parts[0] >= 16)]
        | sort_by(.parts) | reverse |
        first(.[] as $r | ($r.supportedDeviceTypes // $all)[] |
          select(if $device == "" then .identifier | contains(".iPhone-") else .identifier == $device end)
          | [$r.identifier, .identifier] | @tsv) // error("No matching iOS simulator runtime and device")'
}

demo_plan() {
    jq --arg runtime "$1" --arg device "$2" --argjson stress "$3" '
      .runtime=$runtime | .deviceType=$device | .app="LaneFixture.app" |
      .lanes[] |= (. as $lane |
        (if $stress then (if .name=="buyer" then 30 else 35 end) else 1 end) as $n |
        .steps = ([.steps[0]] + [range(1;$n+1) as $i | .steps[1],
          {waitFor: "\($lane.name).count.\($i)"}] + .steps[2:]))' "$root/examples/two-lanes.json"
}

build_app() {
    local sdk
    sdk=$(xcrun --sdk iphonesimulator --show-sdk-path)
    mkdir -p "$app"
    xcrun --sdk iphonesimulator swiftc -parse-as-library -sdk "$sdk" \
        -target "$(uname -m)-apple-ios16.0-simulator" "$root/fixture/LaneFixture.swift" -o "$app/LaneFixture"
    jq -n --arg bundle "$1" '{
        CFBundleExecutable:"LaneFixture", CFBundleIdentifier:$bundle, CFBundleName:"LaneFixture",
        CFBundlePackageType:"APPL", CFBundleVersion:"1", CFBundleShortVersionString:"1.0",
        CFBundleSupportedPlatforms:["iPhoneSimulator"], MinimumOSVersion:"16.0", UIDeviceFamily:[1,2],
        UILaunchScreen:{}, UISupportedInterfaceOrientations:["UIInterfaceOrientationPortrait"],
        UIApplicationSceneManifest:{UIApplicationSupportsMultipleScenes:false,UISceneConfigurations:{}}
    }' | plutil -convert xml1 -o "$app/Info.plist" -
    codesign --force --sign - "$app"
}

check_capacity() {
    local slots
    slots=$("$bin" status | jq -er --arg d "$device" --arg r "$runtime" '
      .capacity.free + ([.lanes[] | select(.state=="idle" and .device==$d and .runtime==$r)] | length)')
    (( devices <= slots )) || die "Requested $devices devices, $slots available including matching warm devices. Check simgleis status and SIMGLEIS_MAX_LANES."
}

stage_lane() {
    local name=$1 role=$2
    local cmd=("$bin" --lane "$name")
    "${cmd[@]}" up --device "$device" --runtime "$runtime"
    "${cmd[@]}" install "$app"
    if [[ $view_only == true ]]; then
        "${cmd[@]}" launch --no-repair-input "$bundle" -- --scenario "$role"
    else
        "${cmd[@]}" launch "$bundle" -- --scenario "$role"
    fi
    if [[ $view_only == false ]]; then
        "${cmd[@]}" wait "$role.open"
    fi
}

wait_batch() {
    local pid rc=0
    for pid in ${workers[@]+"${workers[@]}"}; do wait "$pid" || rc=$?; done
    workers=()
    return "$rc"
}

cleanup_demo() {
    local rc=$? name
    trap - EXIT
    trap '' INT TERM
    if [[ -n ${server:-} ]]; then
        kill -TERM "$server" 2>/dev/null || :
        wait "$server" 2>/dev/null || :
    fi
    wait_batch || :
    for name in ${names[@]+"${names[@]}"}; do
        "$bin" --lane "$name" release || { echo "Check simgleis status for $name" >&2; rc=1; }
    done
    exit "$rc"
}

# Measure complete CLI calls, including startup and device identity checks.
# The initial wait in stage_lane has already started the serve-sim helper.
bench_lane() {
    local name=$1 samples=$2 output=$3 i
    local TIMEFORMAT='%3R' LC_ALL=C
    local -x SIMGLEIS_TRACE_FILE="$output.jsonl" SIMGLEIS_STATS=0
    local cmd=("$bin" --lane "$name")
    "${cmd[@]}" wait "${name%%-*}.count.0"
    for ((i=0; i<=samples; i++)); do
        # Send errors to the terminal, leaving only Bash's elapsed time on fd 2.
        { time "${cmd[@]}" tap 0.5 0.5 2>&3; } 3>&2 2>>"$output"
    done
    "${cmd[@]}" wait "${name%%-*}.count.$((samples+1))"
}

benchmark() {
    [[ ${SIMGLEIS_TAP_MS:-40} =~ ^([89]|[1-9][0-9]|100)$ ]] || die "SIMGLEIS_TAP_MS must be 8 to 100"
    local samples=$1 dir="$build/bench-$suffix" name
    mkdir "$dir"
    for name in "${names[@]}"; do
        bench_lane "$name" "$samples" "$dir/$name.seconds" &
        workers+=("$!")
    done
    wait_batch
    local revision
    revision=$(git -C "$root" describe --always --dirty 2>/dev/null || echo unknown)
    local backend=simulator
    if [[ $runtime == mock ]]; then backend=mock; fi
    jq -n --arg driver "${SIMGLEIS_DRIVER:-serve-sim}" --arg hold "${SIMGLEIS_TAP_MS:-40}" --arg backend "$backend" --arg profile "${SIMGLEIS_PROFILE_BENCH:-0}" --arg revision "$revision" --arg host "$(uname -mrs)" --arg runtime "$runtime" --arg device "$device" --argjson samples "$samples" '
      [inputs | {name:(input_filename | split("/") | last | split(".")[0]),ms:(. * 1000 | round)}]
      | group_by(.name) | map(
          if length != $samples+1 then error("incomplete timing data") else . end
          | (.[1:] | map(.ms) | sort) as $warm
          | {name:.[0].name,firstMs:.[0].ms,verifiedTaps:length,
             p50Ms:$warm[($samples*0.5|ceil)-1],p95Ms:$warm[($samples*0.95|ceil)-1],
             warmMs:.[1:]|map(.ms)}
        ) | {tapMs:($hold|tonumber),backend:$backend,driver:$driver,profiled:($profile=="1"),revision:$revision,host:$host,recordedAt:(now|todate),runtime:$runtime,device:$device,samples:$samples,lanes:.}' "$dir"/*.seconds >"$dir/report.json"
    jq -r '.lanes[] | "\(.name)  first \(.firstMs) ms  warm p50 \(.p50Ms) ms  p95 \(.p95Ms) ms  verified \(.verifiedTaps) taps"' "$dir/report.json"
    jq -s '{traceEvents:sort_by(.ts),displayTimeUnit:"ms"}' "$dir"/*.jsonl >"$dir/trace.json"
    echo "Trace: $dir/trace.json"
    echo "Report: $dir/report.json"
}

interactive_demo() {
    local suffix i role name rc=0
    local extra=()
    suffix=$(uuidgen | cut -c1-10 | tr '[:upper:]' '[:lower:]')
    names=()
    workers=()
    server=''
    trap cleanup_demo EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM
    for ((i=0; i<devices; i++)); do
        role=buyer
        if (( i % 2 )); then role=seller; fi
        name="$role-$suffix-$((i+1))"
        names+=("$name")
        echo "Preparing $name"
        stage_lane "$name" "$role" &
        workers+=("$!")
        if (( ${#workers[@]} >= jobs )); then wait_batch; fi
    done
    wait_batch
    if [[ ${loop_bench:-false} == true ]]; then
        local dir="$build/loop-$suffix"
        mkdir "$dir"
        BENCH_REPORT="$dir" BENCH_REVISION="$(git -C "$root" describe --always --dirty)" \
            bun "$root/tests/integration/mcp-bench.ts" "$bin" loop "$devices" "$1" "${names[@]}"
        echo "Report: $dir/report.json"
        return
    fi
    if [[ -n ${1:-} ]]; then benchmark "$1"; return; fi
    if [[ $view_only == true ]]; then extra+=(--view-only); fi
    echo "Open the local URL below. Ctrl-C releases the demo lanes."
    "$bin" dashboard ${extra[@]+"${extra[@]}"} &
    server=$!
    wait "$server" || rc=$?
    server=''
    return "$rc"
}

main() {
    local loop_bench=false interactive=false prepare=false stress=false choice bench=""
    view_only=false jobs=2 devices='' runtime='' device=''
    while (( $# )); do
        case $1 in
            --interactive) interactive=true ;;
            --view-only) interactive=true; view_only=true ;;
            --stress) stress=true ;;
            --prepare-only) prepare=true ;;
            --bench|--bench-loop)
                if [[ $1 == --bench-loop ]]; then loop_bench=true; export SIMGLEIS_DAEMON=${BENCH_DAEMON:-1}; fi
                [[ ${2:-} =~ ^[1-9][0-9]{0,2}$ ]] || die "Expected 1 to 999 warm samples"
                interactive=true; bench=$2; shift ;;
            --jobs|--devices|--runtime|--device)
                (( $# >= 2 )) || die "Missing value for $1"
                printf -v "${1#--}" '%s' "$2"
                shift ;;
            -h|--help)
                echo 'Usage: bash scripts/demo.sh [--interactive|--view-only|--bench N|--bench-loop N] [--devices N] [--jobs N] [--stress] [--prepare-only] [--runtime ID] [--device ID]'
                return ;;
            *) die "Unknown option $1" ;;
        esac
        shift
    done
    [[ -z $bench || $view_only == false ]] || die "Benchmarks require input"
    [[ $jobs =~ ^[1-9][0-9]*$ ]] || die "Expected a positive job count"
    if [[ -n $devices ]]; then
        [[ $interactive == true && $devices =~ ^[1-9][0-9]*$ ]] || die "--devices requires a positive count and --interactive or --view-only"
    else devices=2; fi
    [[ $interactive == false || ($stress == false && $prepare == false) ]] || die "Interactive mode cannot use --stress or --prepare-only"
    [[ $(uname -s) == Darwin ]] || die "The live demo requires macOS and Xcode."
    cd "$root"
    export PATH="$root/node_modules/.bin:$PATH"
    local tools=(cargo xcrun codesign plutil jq uuidgen) tool
    if [[ $view_only == false ]]; then
        [[ $(uname -m) == arm64 ]] || die "Input requires native Apple Silicon."
        case ${SIMGLEIS_DRIVER:-serve-sim} in
            native|native-ffi)
                [[ ${SIMGLEIS_NATIVE_LIB:-} == /* && -f $SIMGLEIS_NATIVE_LIB ]] || die "Set SIMGLEIS_NATIVE_LIB to an absolute library path."
                ;;
            native-ipc) tools+=(simgleis-native) ;;
            *) tools+=(node serve-sim) ;;
        esac
    fi
    if [[ $loop_bench == true ]]; then tools+=(bun); fi
    for tool in "${tools[@]}"; do command -v "$tool" >/dev/null || die "Missing $tool. See README.md."; done
    choice=$(xcrun simctl list --json | select_device "$runtime" "$device")
    IFS=$'\t' read -r runtime device <<< "$choice"
    echo "$runtime $device"
    build_cli
    if [[ -n $bench ]]; then export SIMGLEIS_STATS=0; fi
    if [[ $interactive == true ]]; then check_capacity; fi
    mkdir -p "$build"
    demo_plan "$runtime" "$device" "$stress" > "$build/demo.json"
    bundle=$(jq -er .bundleId "$build/demo.json")
    build_app "$bundle"
    "$bin" check "$build/demo.json"
    if [[ $interactive == true ]]; then interactive_demo "$bench"
    elif [[ $prepare == false ]]; then exec "$bin" run "$build/demo.json" --jobs "$jobs"; fi
}

if [[ ${BASH_SOURCE[0]} == "$0" ]]; then main "$@"; fi
