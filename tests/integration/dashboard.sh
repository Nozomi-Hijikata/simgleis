#!/usr/bin/env bash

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
    api resources 403 denied
    api screen 200 buyer "$a" & one=$!
    api screen 200 seller "$b" & two=$!
    wait "$one"; wait "$two"
    [[ $(grep -c '^inventory$' events) == 1 ]] || fail_assertion
    for lane in "$a" "$b"; do
        name=$(field .name "$lane")
        [[ $(tail -c 36 "$name") == "$(field .udid "$lane")" ]] || fail_assertion
        tag=$(awk 'tolower($1)=="x-simgleis-frame:" {print $2}' "$name.headers" | tr -d '\r')
        api screen 204 same "$lane" "$tag"
        [[ ! -s same ]] || fail_assertion
        api tap 403 denied "$lane"
        api inspect 403 denied "$lane"
    done
    sg release --lane buyer
    api screen 409 stale "$a" "$tag"
    api screen 200 still "$b"
    [[ $(tail -c 36 still) == "$(field .udid "$b")" ]] || fail_assertion
    stop_child 130
}

dashboard() {
    lane=$(sg up)
    launch_buyer
    "$binary" dashboard --agent viewer >server.log &
    child=$!
    read_url
    [[ $url == http://localhost:* ]] || fail_assertion
    url=${url/localhost/127.0.0.1} api list 200 numeric
    token=invalid api list 403 denied
    api list 200 listing
    assert_json '.lanes[0].controllable==false' <listing
    api screen 409 denied "$lane"
    lane=$(sg up --share)
    api screen 200 shared "$lane"
    [[ $(tail -c 36 shared) == "$(field .udid "$lane")" ]] || fail_assertion
    sg inspect
    api inspect 200 tree "$lane"; grep -q buyer.open tree
    api tap 200 sent "$lane"
    api inspect 200 tree "$lane"; grep -q buyer.cart tree
    [[ $(grep -c '^helper ' events) == 1 ]] || fail_assertion
    sg up --private
    api screen 409 stale "$lane"
    sg release --pool; sg up --share
    api screen 409 stale "$lane"
    stop_child 130
}

daemon_dashboard() {
    export SIMGLEIS_DAEMON=1
    sg up
    "$binary" dashboard >server.log &
    child=$!
    read_url
    api list 200 listing
    stop_child 130
    sg renew
    sg release
    sg daemon stop
}
