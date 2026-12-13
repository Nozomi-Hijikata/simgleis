#!/usr/bin/env bash
# Each case owns an isolated registry and a process-level simulator double.
# shellcheck source=tests/sandbox.sh
source "$(dirname "$0")/sandbox.sh"
# shellcheck source=scripts/demo.sh
source "$repo/scripts/demo.sh"
checker="$repo/.agents/skills/simgleis/scripts/report.sh"

sg() { "$binary" "$@"; }
expect_exit() {
    local expected=$1 actual=0
    shift
    "$@" >output.log 2>error.log || actual=$?
    if [[ $expected != "$actual" ]]; then
        echo "Expected $expected, got $actual for $*" >&2
        cat output.log error.log >&2
        return 1
    fi
}
reject() { expect_exit 2 sg "$@"; }
field() { jq -er "$1" <<< "$2"; }
assert_json() { jq -e "$1" >/dev/null; }
event_order() { awk -v pattern="$1" '$1 ~ pattern {print $1}' events | paste -sd ' ' -; }
save_plan() { jq "$@" plan.json >new.json; mv new.json plan.json; }
report() { jq -e ".lanes | $1" runs/*/report.json >/dev/null; }
launch_buyer() { sg launch app -- buyer; }
stop_child() {
    local status=0
    kill -TERM "$child"
    wait "$child" || status=$?
    child=''
    [[ $status == "$1" ]]
}

persistent() {
    first=$(sg acquire --name one)
    id=$(field .udid "$first")
    assert_json '.name=="one" and .state=="ready"' <<< "$first"
    sg up --lane one | assert_json ".udid==\"$id\""
    reject up --lane one --agent other
    reject tap --lane one --agent other .5 .5
    reject release --lane one --agent other
    sg --lane one install Fixture.app
    sg --lane one launch dev.simgleis.LaneFixture -- --scenario buyer
    sg inspect --lane one | assert_json '.elements[0].id=="buyer.open"'
    reject tap --lane one 1.1 0
    sg tap --lane one .5 .5
    sg wait --lane one buyer.cart
    sg screenshot --lane one -o proof.png
    [[ $(tail -c 36 proof.png) == "$id" ]]
    reject screenshot --lane one -o proof.png
    sg terminate --lane one dev.simgleis.LaneFixture
    sg release --lane one
    sg status | assert_json '.lanes==[]'
}
helper_lifetime() {
    first=$(sg up)
    endpoint="$SIMGLEIS_HOME/registry-v1/logs-$(field .udid "$first")/endpoint"
    launch_buyer
    sg screenshot
    [[ ! -e $endpoint ]]
    MODE=wrong reject inspect
    [[ ! -e $endpoint ]]
    sg inspect
    [[ $(jq -r .lease "$endpoint") == "$(field .lease "$first")" ]]
    new=$(sg up --share)
    sg inspect
    [[ $(jq -r .lease "$endpoint") == "$(field .lease "$new")" ]]
    MODE=uncertain reject tap .5 .5
    sg wait buyer.cart
    [[ $(grep -c '^tap ' events) == 1 && $(grep -c '^helper ' events) == 3 ]]
    sg release --pool
    [[ ! -e $endpoint ]]
}
idle_helper_expires() {
    id=$(sg up --ttl 2 | jq -r .udid)
    launch_buyer
    sg inspect
    dir=$SIMGLEIS_HOME/registry-v1
    endpoint=$dir/logs-$id/endpoint
    [[ -e $endpoint ]]
    until [[ ! -e $endpoint ]]; do ((SECONDS < 6)); sleep 0.05; done
    reject inspect
    sg release
}
verified_tap() {
    sg up; launch_buyer
    sg tap-id buyer.open --wait-for buyer.cart
    [[ $(event_order '^(helper|ax|tap)$') == 'helper ax tap ax' ]]
    sg release
    sg up; launch_buyer
    MODE=broken-ax reject tap .5 .5 --wait-for buyer.cart
    [[ $(grep -c '^tap ' events) == 2 ]]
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
    [[ $(grep -c '^tap ' events) == 1 ]]
    sg release
}
exclusive_device_lock() {
    sg up; sg up --lane other
    MODE=block "$binary" install Fixture.app &
    child=$!
    wait_file waiting
    reject release
    sg renew --lane other
    touch unblock
    wait "$child"
    child=''
    sg release
}
demo_lifecycle() {
    bin=$binary app=Fixture.app bundle=dev.simgleis.LaneFixture
    runtime=$(jq -r .runtime plan.json)
    device=$(jq -r .deviceType plan.json)
    view_only=false jobs=2 devices=5
    expect_exit 2 bash -c 'source "$1"; bin=$2; devices=5 device=test runtime=test; check_capacity' _ "$repo/scripts/demo.sh" "$binary"
    [[ ! -e events ]]
    devices=4
    check_capacity
    interactive_demo >server.log &
    child=$!
    read_url
    sg status | assert_json '(.lanes|length)==4'
    stop_child 143
    sg status | assert_json '.lanes==[]'
}
two_worktrees() {
    git init -q
    git -c user.name=Simulator -c user.email=test@example.org -c commit.gpgsign=false commit -q --allow-empty -m test
    git worktree add -q --detach second HEAD
    first=$(sg up)
    second=$(cd second && sg up)
    [[ $(field .name "$first") != "$(field .name "$second")" && $(field .udid "$first") != "$(field .udid "$second")" ]]
    [[ $(cd Fixture.app && sg renew | jq -r .name) == "$(field .name "$first")" ]]
    (cd second; reject release --lane "$(field .name "$first")"; sg release)
    sg release
}
pool() {
    warm=$(sg pool warm 1 | jq '.lanes[0]')
    sg pool warm 1
    [[ $(field .state "$warm") == idle ]]
    first=$(sg up --agent a --share)
    id=$(field .udid "$first")
    [[ $id == "$(field .udid "$warm")" ]]
    sg launch --agent a app -- buyer
    sg release --agent a --pool
    second=$(sg up --agent b)
    [[ $(field .udid "$second") == "$id" && $(field .lease "$first") != "$(field .lease "$second")" ]]
    assert_json '.shared==false' <<< "$second"
    [[ ! -e devices/$id/role ]]
    sg pool drain; sg renew --agent b; sg release --agent b --pool
    sg pool drain
    sg status | assert_json '.lanes==[]'
    [[ $(grep -c '^create ' events) == 1 ]]
}
resource_admission() {
    export SIMGLEIS_MAX_LANES=2
    sg up --agent one
    sg run plan.json
    [[ $(event_order 'create|delete') == 'create create delete create delete' ]]
    sg up --agent two
    reject up --agent three
    reject run plan.json
    sg release --agent one
    export SIMGLEIS_RESERVE_MB=999999999
    reject up --agent three
    sg status | assert_json '.capacity.free==0'
    sg release --agent two
}
expiry_and_identity() {
    id=$(sg up --ttl 1 | jq -r .udid)
    sleep 1.1
    reject renew
    sg status | assert_json '.lanes[0].state=="expired"'
    name=devices/$id/name
    cp "$name" original
    echo 'Other device' > "$name"
    reject prune
    [[ -f $name ]]
    mv original "$name"
    sg prune
    [[ ! -e $name ]]
}

# Save binary responses directly. Never put PNG bytes in a shell variable.
api() {
    local op=$1 expected=$2 out=$3 lane=${4:-} tag=${5:-} body status
    body=$(jq -nc --arg op "$op" --argjson l "${lane:-null}" '
        {op:$op} + (if $l then {name:$l.name,lease:$l.lease} else {} end)
        + (if $op=="tap" then {x:0.5,y:0.5} else {} end)')
    status=$(curl -q -sS --noproxy '*' --max-time 8 -D "$out.headers" -o "$out" -w '%{http_code}' \
        -H "Content-Type: application/json" -H "X-Simgleis: $token" -H "X-Simgleis-Frame: $tag" \
        -d "$body" "${url%#*}api")
    [[ $status == "$expected" ]] || { echo "$op returned $status instead of $expected" >&2; return 1; }
}
view_only_dashboard() {
    rm serve-sim
    a=$(sg up --lane buyer)
    b=$(sg up --lane seller)
    MODE=inventory "$binary" dashboard --view-only >server.log &
    child=$!
    read_url
    api list 200 listing
    assert_json '.viewOnly' <listing
    api screen 200 buyer "$a" & one=$!
    api screen 200 seller "$b" & two=$!
    wait "$one"; wait "$two"
    [[ $(grep -c '^inventory$' events) == 1 ]]
    for lane in "$a" "$b"; do
        name=$(field .name "$lane")
        [[ $(tail -c 36 "$name") == "$(field .udid "$lane")" ]]
        tag=$(awk 'tolower($1)=="x-simgleis-frame:" {print $2}' "$name.headers" | tr -d '\r')
        api screen 204 same "$lane" "$tag"
        [[ ! -s same ]]
        api tap 403 denied "$lane"
        api inspect 403 denied "$lane"
    done
    sg release --lane buyer
    api screen 409 stale "$a" "$tag"
    api screen 200 still "$b"
    [[ $(tail -c 36 still) == "$(field .udid "$b")" ]]
    stop_child 130
}
dashboard() {
    lane=$(sg up)
    launch_buyer
    "$binary" dashboard --agent viewer >server.log &
    child=$!
    read_url
    token=invalid api list 403 denied
    api list 200 listing
    assert_json '.lanes[0].controllable==false' <listing
    api screen 409 denied "$lane"
    lane=$(sg up --share)
    api screen 200 shared "$lane"
    [[ $(tail -c 36 shared) == "$(field .udid "$lane")" ]]
    sg inspect
    api inspect 200 tree "$lane"; grep -q buyer.open tree
    api tap 200 sent "$lane"
    api inspect 200 tree "$lane"; grep -q buyer.cart tree
    [[ $(grep -c '^helper ' events) == 1 ]]
    sg up --private
    api screen 409 stale "$lane"
    sg release --pool; sg up --share
    api screen 409 stale "$lane"
    stop_child 130
}

plan_generation() {
    device_json='{"runtimes":[{"identifier":"com.iOS-18-9","version":"18.9"},{"identifier":"com.iOS-18-10","version":"18.10"}],"devicetypes":[{"identifier":"com.iPhone-16"}]}'
    [[ $(select_device '' '' <<< "$device_json") == $'com.iOS-18-10\tcom.iPhone-16' ]]
    for stress in false true; do
        demo_plan ios phone "$stress" | jq '.app="Fixture.app"' >plan.json
        sg check plan.json
        jq -e --argjson stress "$stress" '[.lanes[].steps[-3].waitFor] ==
            (if $stress then ["buyer.count.30","seller.count.35"] else ["buyer.count.1","seller.count.1"] end)' plan.json
    done
}
parallel() {
    MODE=overlap sg run plan.json
    report 'map(.name)==["buyer","seller"] and .[0].udid!=.[1].udid and all(.[];.cleanup=="passed")'
    bash "$checker" runs/*/report.json --require-overlap
    for i in 0 1; do
        path=$(jq -r ".lanes[$i].screenshots[0]" runs/*/report.json)
        [[ $(tail -c 36 runs/*/"$path") == "$(jq -r ".lanes[$i].udid" runs/*/report.json)" ]]
    done
    files=(devices/*/name)
    [[ ${#files[@]} == 1 ]]
    jq '.lanes[0].screenshots=["../escape.png"]' runs/*/report.json >bad.json
    expect_exit 2 bash "$checker" bad.json
    jq '.lanes[0].udid=.lanes[1].udid | .lanes[].screenshots=[]' runs/*/report.json >duplicate.json
    expect_exit 1 bash "$checker" duplicate.json
}
bounded_screenshot_only() {
    rm serve-sim
    save_plan '.lanes+=[{name:"third"}] | .lanes[].steps=[{screenshot:"test"}]'
    sg run plan.json -j 1
    bash "$checker" runs/*/report.json
    expect_exit 1 bash "$checker" runs/*/report.json --require-overlap
    [[ $(event_order 'create|delete') == 'create delete create delete create delete' ]]
}
preflight() {
    MODE=missing reject run plan.json
    reject run plan.json -j 0
    for step in '{"tap":[-1,0]}' '{"unknown":true}' '{"screenshot":"../escape"}' \
        '{"tap":[0,0],"waitFor":"x"}' '{"screenshot":"cart"}'; do
        save_plan --argjson step "$step" '.lanes[0].steps[0]=$step'
        reject run plan.json
    done
    [[ ! -e events ]]
}
slim_profile() {
    ln -s "$repo/tests/fake.sh" simslim
    save_plan '.slimProfile="profile.json"|.requires=["push","storekit"]'
    reject run plan.json
    [[ ! -e events ]]
    echo '{"name":"test"}' >profile.json
    sg run plan.json
    for id in $(jq -r '.lanes[].udid' runs/*/report.json); do
        [[ $(awk -v id="$id" '$2==id {print $1}' events | sed -n '4,7p' | paste -sd ' ' -) == 'on verify doctor install' ]]
    done
}
wrong_target() {
    MODE=wrong expect_exit 1 sg run plan.json
    [[ -z $(event_order '^(tap|ax)$') ]]
    report 'all(.[];.cleanup=="passed")'
}
uncertain_tap() {
    MODE=uncertain expect_exit 1 sg run plan.json
    [[ $(grep -c '^tap ' events) == 2 ]]
    report 'all(.[];.error.step==2)'
}
recovery() {
    MODE=fail expect_exit 1 sg run plan.json
    expect_exit 1 bash "$checker" runs/*/report.json
    report '.[1].status=="passed" and .[0].cleanupError and .[0].error'
    name=devices/$(jq -r '.lanes[0].udid' runs/*/report.json)/name
    cp "$name" original
    echo 'someone else' >"$name"
    expect_exit 1 sg cleanup runs/*
    [[ $(<"$name") == 'someone else' ]]
    mv original "$name"
    sg cleanup runs/*
    sg cleanup runs/*
    [[ ! -e $name ]]
}
cancel() {
    MODE=interrupt "$binary" run plan.json -j 1 &
    child=$!
    wait_file waiting
    sg status | assert_json '.capacity.batch==1'
    reject cleanup runs/*
    stop_child 130
    report 'map(.status)==["cancelled","cancelled"] and .[0].cleanup=="passed" and .[1].udid==null'
}

migrate_registry() {
    local dir="$SIMGLEIS_HOME/registry-v1" key other lease
    mkdir -p "$dir"
    key=$(uuidgen)
    other=$(uuidgen)
    lease=$(uuidgen)
    jq -n --arg key "$key" --arg lease "$lease" --arg tree "$PWD" '{
        key:$key,name:"legacy",udid:null,device:"test",runtime:"test",
        owner:{worktree:$tree,agent:"default"},phase:"preparing",
        lease:$lease,expires:4102444800,ttl:3600,shared:false
    }' >"$dir/$key.json"
    # Two active rows with the same name must roll back the entire import.
    jq --arg key "$other" --arg lease "$(uuidgen)" '.key=$key | .lease=$lease' "$dir/$key.json" >"$dir/$other.json"
    reject status
    [[ -f $dir/$key.json && -f $dir/$other.json ]]
    rm "$dir/$other.json"
    sg status | jq -e --arg lease "$lease" '.lanes|length==1 and .[0].lease==$lease' >/dev/null
    [[ -s $dir/state.sqlite3 && -s $dir/legacy/$key.json && ! -e $dir/$key.json ]]
    # Resume between the commit and the archive rename.
    mv "$dir/legacy/$key.json" "$dir/$key.json"
    sg status | assert_json '.lanes[0].name=="legacy"'
    jq '.name="unexpected"' "$dir/legacy/$key.json" >"$dir/$key.json"
    reject status
    rm "$dir/$key.json"
    sg status | assert_json '.lanes[0].name=="legacy"'
}
telemetry() {
    sg up --lane probe
    sg launch --lane probe app -- never-record-this
    reject tap --lane probe 2 0
    SIMGLEIS_STATS=0 sg renew --lane probe
    sg release --lane probe
    sg stats --lane probe | assert_json '.samples==4 and any(.operations[]; .operation=="tap" and .failures==1 and .p95Ms==null)'
    sg stats --lane different | assert_json '.samples==0'
    sg trace --limit 2 | assert_json '(.traceEvents|length)==2 and .traceEvents[0].args.success==false and .traceEvents[1].name=="release"'
    sg trace | assert_json '(tostring|contains("never-record-this")|not)'
    reject stats --limit 0
}

cases=(migrate_registry telemetry persistent helper_lifetime idle_helper_expires verified_tap element_tap exclusive_device_lock
       demo_lifecycle two_worktrees pool resource_admission expiry_and_identity
       view_only_dashboard dashboard plan_generation parallel bounded_screenshot_only
       preflight slim_profile wrong_target uncertain_tap recovery cancel)
for test_case in "${cases[@]}"; do
    echo "Testing $test_case" >&2
    (
        set -E
        trap 'echo "Failed $test_case at $LINENO: $BASH_COMMAND" >&2' ERR
        SECONDS=0
        start_case
        "$test_case"
        [[ $(<devices/untouched/name) == 'Developer phone' ]]
    ) >/dev/null
done
echo "Passed ${#cases[@]} simulator contracts"
