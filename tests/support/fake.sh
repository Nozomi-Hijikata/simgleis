#!/usr/bin/env bash
# One process per tool call. Never delegate to the host's simulator tools.
set -euo pipefail
cd "${TEST_ROOT:?}"
mode=${MODE:-}
if [[ -n ${TEST_COUNT_TOOLS:-} ]]; then printf '%s %s\n' "${0##*/}" "${1:-}" >>tools.log; fi
event() { printf '%s\n' "$*" >>events; }
snapshot() {
    local path state
    for path in devices/*/name; do
        [[ -f $path ]] || continue
        state=Shutdown
        if [[ -f ${path%/*}/booted ]]; then state=Booted; fi
        printf '%s\t%s\t%s\n' "$path" "$(<"$path")" "$state"
    done | jq -Rns --arg mode "$mode" --slurpfile plan plan.json '
        {devicetypes:[{identifier:$plan[0].deviceType}],
         runtimes:[{identifier:$plan[0].runtime,isAvailable:($mode!="missing")}],
         devices:{ios:[inputs|split("\n")[]|select(length>0)|split("\t")|
            {udid:(.[0]|split("/")[1]),name:.[1],state:.[2]}]}}'
}
case ${0##*/} in
    uuidgen)
        if [[ -r /proc/sys/kernel/random/uuid ]]; then cat /proc/sys/kernel/random/uuid
        else /usr/bin/uuidgen; fi ;;
    plutil) echo dev.simgleis.LaneFixture ;;
    xcrun)
        [[ $1 == simctl ]] || exit 1
        action=$2 id=$3
        if [[ $action == list ]]; then
            if [[ $mode == inventory ]]; then event inventory; sleep 0.2; fi
            snapshot
            exit 0
        fi
        if [[ $action == help && $id == clone ]]; then exit 0; fi
        if [[ $action == create ]]; then
            uid=$(uuidgen)
            mkdir "devices/$uid"
            echo "$id" > "devices/$uid/name"
            event create "$uid"
            echo "$uid"
            exit 0
        fi
        d=devices/$id
        name=$(<"$d/name")
        [[ $name == simgleis-* ]] || exit 1
        event "$action" "$id"
        case $action in
            boot)
                touch "$d/booted"
                if [[ $mode == overlap ]]; then
                    until [[ $(snapshot | jq '.devices.ios|length') -ge 3 ]]; do
                        (( SECONDS < 6 )) || exit 1; sleep 0.02
                    done
                fi ;;
            bootstatus) ;;
            spawn)
                [[ $4 == notifyutil && $5 == -g && $6 == com.apple.coredevice.dtuhidd.active ]] || exit 1
                if [[ -f "$d/blocked" ]]; then echo "$6 1"; else echo "$6 0"; fi ;;
            clone)
                [[ ! -e $d/booted && $mode != fail_clone ]] || exit 1
                uid=$(uuidgen)
                cp -R "$d" "devices/$uid"
                echo "$4" >"devices/$uid/name"
                echo "$uid" ;;
            shutdown) rm -f "$d/booted" ;;
            erase) [[ ! -e $d/booted ]] || exit 1; rm -f "$d/tap" "$d/role" ;;
            install|delete)
                if [[ $mode == fail && $name == *-buyer-* ]]; then exit 1; fi
                if [[ $action == delete ]]; then rm "$d/name"
                elif [[ $mode == block ]]; then
                    touch waiting
                    until [[ -f unblock ]]; do (( SECONDS < 8 )) || exit 1; sleep 0.02; done
                elif [[ $mode == interrupt ]]; then touch waiting; exec sleep 20; fi ;;
            launch) echo "${!#}" > "$d/role" ;;
            terminate) ;;
            io)
                [[ $4 == screenshot && $5 == --type=png ]] || exit 1
                if [[ -n ${TEST_SCREEN:-} ]]; then cp "$TEST_SCREEN" "$6"
                else printf '\211PNG\r\n\032\n%s' "$id" > "$6"; fi ;;
            *) exit 2 ;;
        esac ;;
    simslim)
        if [[ $1 == --help ]]; then exit 0; fi
        [[ -f devices/$2/name ]] || exit 1
        case $1 in
            doctor) [[ $# == 4 && $3 == --requires && $4 == push,storekit ]] ;;
            on|verify)
                [[ $* == *' --profile profile.json' ]] || exit 1
                if [[ $1 == on ]]; then [[ $* == *' --no-reboot '* ]]; fi ;;
            *) exit 2 ;;
        esac
        event "$1" "$2" ;;
    serve-sim)
        [[ -z ${SERVE_SIM_URL+x} ]] || exit 1
        case $1 in
            --version) echo 0.1.50; exit 0 ;;
            repair-input)
                [[ $2 == -d && -f devices/$3/blocked ]] || exit 1
                event repair "$3"
                [[ $mode != repair_failure ]] || exit 1
                rm "devices/$3/blocked"
                exit 0 ;;
            --no-preview)
                [[ $2 == --quiet && $3 == --port && $# == 5 ]] || exit 1
                event helper "$5"
                if [[ $mode == port_collision && ! -f collided ]]; then touch collided; echo EADDRINUSE >&2; exit 1; fi
                echo "$4" > "devices/$5/port"
                uid=$5
                if [[ -n ${TEST_LIVE:-} ]]; then exec bun "$TEST_LIVE" "$4" "$5"; fi
                if [[ $mode == wrong ]]; then uid=other; fi
                printf '{"device":"%s","port":%s}\n' "$uid" "$4"
                exec sleep 30 ;;
        esac
        action=$1
        shift
        if [[ $action == gesture ]]; then
            jq -e 'length==13 and .[0].type=="begin" and .[-1].type=="end"' <<<"$1" >/dev/null
            if [[ $2 == --raw ]]; then shift; fi
            [[ $2 == --url && $4 == -d ]] || exit 1
            exit 0
        elif [[ $action == type ]]; then
            [[ $1 == --stdin && $2 == --url && $4 == -d && $(cat) == "hello test" ]] || exit 1
            exit 0
        fi
        if [[ $action == tap ]]; then
            jq -ne --argjson x "$1" --argjson y "$2" '$x>0.49 and $x<0.51 and $y>0.49 and $y<0.51' >/dev/null
            shift 2
        fi
        d=devices/$4
        [[ $1 == --url && $2 == "http://127.0.0.1:$(<"$d/port")" && $3 == -d ]] || exit 1
        role=$(<"$d/role")
        event "$action" "$4"
        if [[ $action == tap ]]; then
            (set -C; : > "$d/tap")
            [[ $mode != uncertain ]] || exit 1
        else
            [[ $action == ax && $mode != broken-ax ]] || exit 1
            if [[ -n ${TEST_LOOP:-} ]]; then
                count=$(grep -c "^tap $4$" events || :)
                jq -n --arg role "$role" --arg count "$count" '{screen:{width:400,height:800},elements:[["open",("count."+$count)][] as $key | {id:($role+"."+$key),role:"button",type:"Button",enabled:true,frame:{x:100,y:350,width:200,height:100}}]}'
                exit 0
            fi
            if [[ -n ${TEST_BENCH:-} ]]; then
                count=$(grep -c "^tap $4$" events || :)
                jq -n --arg id "$role.count.$count" '{elements:[{id:$id}]}'
                exit 0
            fi
            if [[ $mode == agent_list ]]; then
                jq -n '{screen:{width:400,height:800},elements:[range(100) as $i |
                    {id:("row."+($i|tostring)),label:("Item "+($i|tostring)),role:"button",type:"Button",
                     path:("list/"+($i|tostring)),value:"",enabled:true,frame:{x:0,y:($i*40),width:400,height:40}}]}'
                exit 0
            fi
            if [[ -n ${TEST_COUNT_TOOLS:-} ]]; then
                jq -n --arg id "$role.open" '{screen:{width:400,height:800},elements:[{id:$id,role:"button",type:"Button",enabled:true,frame:{x:100,y:350,width:200,height:100}}]}'
                exit 0
            fi
            key=open
            if [[ -f $d/tap ]]; then
                if [[ $role == buyer ]]; then key=cart; else key=inventory; fi
            fi
            jq -n --arg id "$role.$key" --arg mode "$mode" --arg screen "${TEST_SCREEN:-}" '
               {screen:(if $screen=="" then {width:400,height:800} else {width:390,height:844} end),elements:[range(if $mode=="ambiguous" then 2 else 1 end)|
                {id:$id,enabled:($mode!="disabled"),frame:{x:100,y:350,width:200,height:100}}]}'
        fi ;;
    *) exit 2 ;;
esac
