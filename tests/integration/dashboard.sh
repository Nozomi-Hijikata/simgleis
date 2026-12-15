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
    export MODE=no_driver
    a=$(sg up --lane buyer)
    b=$(sg up --lane seller)
    MODE=inventory "$binary" dashboard --view-only >server.log &
    child=$!
    read_url
    api list 200 listing
    assert_json '.viewOnly and .lanes[0].diskBytes==2147483648' <listing
    local before
    before=$(grep -c "^inventory$" events)
    api resources 403 denied
    api screen 200 buyer "$a" & one=$!
    api screen 200 seller "$b" & two=$!
    wait "$one"; wait "$two"
    [[ $(grep -c '^inventory$' events) == $((before+1)) ]] || fail_assertion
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
    [[ $(grep -c '^open ' events) == 2 ]] || fail_assertion
    sg up --private
    api screen 409 stale "$lane"
    sg release --pool; sg up --share
    api screen 409 stale "$lane"
    stop_child 130
}

daemon_dashboard() {
    export SIMGLEIS_DAEMON=1
    local i port previous
    local -a jobs
    sg dashboard --stop
    [[ $(sg daemon status) == stopped ]] || fail_assertion
    sg up
    for i in 1 2 3 4; do
        sg dashboard >"server-$i" &
        jobs[$i]=$!
    done
    for i in 1 2 3 4; do wait "${jobs[$i]}"; done
    [[ $(sort -u server-* | wc -l) -eq 1 ]] || fail_assertion
    url=$(cat server-1)
    token=${url##*#}
    port=${url##*:}
    port=${port%%/*}
    api list 200 listing
    [[ $(sg dashboard --port "$port") == "$url" ]] || fail_assertion
    reject dashboard --port "$((port == 8484 ? 8485 : 8484))"
    reject dashboard --view-only
    reject dashboard --agent other
    reject dashboard --agent other --stop
    api list 200 listing
    sg dashboard --stop
    sg renew
    previous=$url
    url=$(sg dashboard --port "$port" --view-only)
    [[ $url != "$previous" && $url == "http://localhost:$port/"* ]] || fail_assertion
    api list 403 denied
    token=${url##*#}
    api list 200 listing
    assert_json '.viewOnly and .lanes[0].diskBytes==2147483648' <listing
    sg release
    sg daemon stop
}

expired_dashboard() {
    export SIMGLEIS_DAEMON=1
    local stale active other expired
    stale=$(sg up --lane resume --ttl 1)
    other=$(sg up --lane other --agent other --share --ttl 1)
    expired=$(sg up --lane expired --ttl 1)
    active=$(sg up --lane active)
    sleep 1.1
    url=$(sg dashboard --view-only)
    token=${url##*#}
    api prune 403 denied "$expired"
    sg dashboard --stop
    url=$(sg dashboard)
    token=${url##*#}
    api list 200 listing
    assert_json '.capacity.free==0 and ([.lanes[] | select(.prunable)] | length)==2' <listing
    api prune 409 denied "$active"
    api prune 409 denied "$other"
    sg up --lane resume --ttl 60
    api prune 409 denied "$stale"
    api prune 200 removed "$expired"
    api list 200 listing
    assert_json '.capacity.free==1 and .capacity.managed==3 and all(.lanes[]; .name!="expired")' <listing
    sg up --lane replacement
    sg daemon stop
}
