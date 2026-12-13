#!/usr/bin/env bash
# The functions are also exercised by the simulator doubles.
set -euo pipefail
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
build="$root/build"
app="$build/LaneFixture.app"
bin="$root/target/release/simgleis"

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
    "${cmd[@]}" launch "$bundle" -- --scenario "$role"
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
    if [[ $view_only == true ]]; then extra+=(--view-only); fi
    echo "Open the local URL below. Ctrl-C releases the demo lanes."
    "$bin" dashboard ${extra[@]+"${extra[@]}"} &
    server=$!
    wait "$server" || rc=$?
    server=''
    return "$rc"
}

main() {
    local interactive=false prepare=false stress=false choice
    view_only=false jobs=2 devices='' runtime='' device=''
    while (( $# )); do
        case $1 in
            --interactive) interactive=true ;;
            --view-only) interactive=true; view_only=true ;;
            --stress) stress=true ;;
            --prepare-only) prepare=true ;;
            --jobs|--devices|--runtime|--device)
                (( $# >= 2 )) || die "Missing value for $1"
                printf -v "${1#--}" '%s' "$2"
                shift ;;
            -h|--help)
                echo 'Usage: bash scripts/demo.sh [--interactive|--view-only] [--devices N] [--jobs N] [--stress] [--prepare-only] [--runtime ID] [--device ID]'
                return ;;
            *) die "Unknown option $1" ;;
        esac
        shift
    done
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
        tools+=(node serve-sim)
    fi
    for tool in "${tools[@]}"; do command -v "$tool" >/dev/null || die "Missing $tool. See README.md."; done
    choice=$(xcrun simctl list --json | select_device "$runtime" "$device")
    IFS=$'\t' read -r runtime device <<< "$choice"
    echo "$runtime $device"
    cargo build --locked --release --target-dir "$root/target"
    if [[ $interactive == true ]]; then check_capacity; fi
    mkdir -p "$build"
    demo_plan "$runtime" "$device" "$stress" > "$build/demo.json"
    bundle=$(jq -er .bundleId "$build/demo.json")
    build_app "$bundle"
    "$bin" check "$build/demo.json"
    if [[ $interactive == true ]]; then interactive_demo
    elif [[ $prepare == false ]]; then exec "$bin" run "$build/demo.json" --jobs "$jobs"; fi
}

if [[ ${BASH_SOURCE[0]} == "$0" ]]; then main "$@"; fi
