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
            {udid:(.[0]|split("/")[1]),name:.[1],state:.[2],dataPathSize:2147483648}]}}'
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
                case "$4 $5" in
                    'notifyutil -g')
                        [[ $6 == com.apple.coredevice.dtuhidd.active ]] || exit 1
                        if [[ -f "$d/blocked" ]]; then echo "$6 1"; else echo "$6 0"; fi ;;
                    'notifyutil -s')
                        [[ $6 == com.apple.coredevice.dtuhidd.active && $7 == 0 ]] || exit 1
                        event repair "$id"
                        [[ $mode != repair_failure ]] || exit 1
                        rm "$d/blocked" ;;
                    'launchctl kickstart') [[ $6 == -k && $7 == system/com.apple.backboardd ]] || exit 1 ;;
                    *) exit 2 ;;
                esac ;;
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
    *) exit 2 ;;
esac
