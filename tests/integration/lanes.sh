#!/usr/bin/env bash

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
    [[ $(tail -c 36 proof.png) == "$id" ]] || fail_assertion
    reject screenshot --lane one -o proof.png
    TEST_SCREEN="$repo/docs/dashboard.png" sg diff --lane one "$repo/docs/dashboard.png" --region 0,0,10,10 --max-pixels 0 | assert_json '.passed and .comparedPixels==100 and .changedPixels==0'
    sg terminate --lane one dev.simgleis.LaneFixture
    sg release --lane one
    sg status | assert_json '.lanes==[]'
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

two_worktrees() {
    git init -q
    git -c user.name=Simulator -c user.email=test@example.org -c commit.gpgsign=false commit -q --allow-empty -m test
    git worktree add -q --detach second HEAD
    first=$(sg up)
    second=$(cd second && sg up)
    [[ $(field .name "$first") != "$(field .name "$second")" && $(field .udid "$first") != "$(field .udid "$second")" ]] || fail_assertion
    [[ $(cd Fixture.app && sg renew | jq -r .name) == "$(field .name "$first")" ]] || fail_assertion
    (cd second; reject release --lane "$(field .name "$first")"; sg release)
    sg release
}

pool() {
    warm=$(sg pool warm 1 | jq '.lanes[0]')
    sg pool warm 1
    [[ $(field .state "$warm") == idle ]] || fail_assertion
    first=$(sg up --agent a --share)
    id=$(field .udid "$first")
    [[ $id == "$(field .udid "$warm")" ]] || fail_assertion
    sg launch --agent a app -- buyer
    sg release --agent a --pool
    second=$(sg up --agent b)
    [[ $(field .udid "$second") == "$id" && $(field .lease "$first") != "$(field .lease "$second")" ]] || fail_assertion
    assert_json '.shared==false' <<< "$second"
    [[ ! -e devices/$id/role ]] || fail_assertion
    sg pool drain; sg renew --agent b; sg release --agent b --pool
    sg pool drain
    sg status | assert_json '.lanes==[]'
    [[ $(grep -c '^create ' events) == 1 ]] || fail_assertion
}

resource_admission() {
    export SIMGLEIS_MAX_LANES=2
    sg up --agent one
    sg run plan.json
    [[ $(event_order 'create|delete') == 'create create delete create delete' ]] || fail_assertion
    sg up --agent two
    reject up --agent three
    reject run plan.json
    sg release --agent one
    export SIMGLEIS_RESERVE_MB=999999999
    reject up --agent three
    sg status | assert_json '.capacity.free==0'
    sg release --agent two
}

tracked_app_lifetime() {
    local id
    id=$(sg up | jq -er .udid)
    launch_buyer
    sg up --share --ttl 1 | assert_json '.app=="app" and .shared'
    sleep 1.1
    sg status | assert_json '.lanes[0] | .state=="expired" and .app==null'
    sg up --ttl 60 | assert_json '.app=="app" and .shared==false'
    touch "devices/$id/blocked"
    reject --json-errors launch another
    assert_json '.code=="input_repair_required"' <error.log
    [[ -f devices/$id/blocked ]] || fail_assertion
    xcrun simctl shutdown "$id"
    sg up | assert_json '.app==null'
    sg release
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
    [[ -f $name ]] || fail_assertion
    mv original "$name"
    sg prune
    [[ ! -e $name ]] || fail_assertion
}

# Save binary responses directly. Never put PNG bytes in a shell variable.

checkpoints() {
    local src id cp first second
    src=$(sg up --lane original)
    id=$(field .udid "$src")
    sg launch --lane original app -- buyer
    sg tap-id --lane original buyer.open
    MODE=fail_clone reject checkpoint create failed --lane original
    [[ -f devices/$id/booted ]] || fail_assertion
    sg status | assert_json '.lanes | length==1 and .[0].state=="ready"'
    cp=$(sg checkpoint create logged-in --lane original)
    assert_json '.state=="checkpoint" and .controllable==false' <<<"$cp"
    [[ -f devices/$id/booted && ! -f devices/$(field .udid "$cp")/booted ]] || fail_assertion
    sg checkpoint list | assert_json 'length==1 and .[0].name=="logged-in"'
    reject up --lane logged-in
    reject fork logged-in --lane original
    reject fork logged-in --agent stranger --lane stolen
    reject checkpoint delete logged-in --agent stranger
    reject checkpoint delete original
    reject release --pool --lane logged-in
    first=$(sg fork logged-in --lane a)
    second=$(sg fork logged-in --lane b)
    [[ $(field .udid "$first") != "$(field .udid "$second")" && $(field .lease "$first") != "$(field .lease "$second")" ]] || fail_assertion
    reject fork logged-in --lane overlimit
    sg wait buyer.cart --lane a
    rm "devices/$(field .udid "$first")/tap"
    sg wait buyer.open --lane a
    sg wait buyer.cart --lane b
    sg checkpoint delete logged-in
    sg checkpoint list | assert_json 'length==0'
    sg release --lane original
    sg release --lane a
    sg release --lane b
    sg status | assert_json '.lanes | length==0'
}
