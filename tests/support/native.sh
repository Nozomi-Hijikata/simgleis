#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C
if [[ $1 == --version ]]; then echo 'simgleis-native 1'; exit; fi
packet() {
    local n=${#1}
    printf '%b%s' "$(printf '\\000\\000\\%03o\\%03o' "$((n/256))" "$((n%256))")" "$1"
}
cd "$TEST_ROOT"
id=$2
echo "native-$1 $id" >>events
if [[ ${MODE:-} == wrong ]]; then id=wrong; fi
packet "{\"device\":\"$id\",\"mode\":\"$1\",\"protocol\":1}"
d=devices/$id
if [[ $1 == video ]]; then
    echo "stream $id" >>events
    while true; do
        packet $'\xff\xd8frame\xff\xd9'
        sleep 0.1
    done
    exit
fi
while IFS= read -r cmd; do
    op=$(jq -r .op <<<"$cmd")
    echo "$op $id" >>events
    case $op in
        ax)
            role=$(<"$d/role")
            key=open
            if [[ -f $d/tap ]]; then
                if [[ $role == buyer ]]; then key=cart; else key=inventory; fi
            fi
            packet "[{\"frame\":{\"x\":0,\"y\":0,\"width\":400,\"height\":800},\"role_description\":\"application\",\"children\":[{\"AXUniqueId\":\"$role.$key\",\"frame\":{\"x\":100,\"y\":350,\"width\":200,\"height\":100},\"role_description\":\"button\",\"children\":[]}]}]"
            continue ;;
        touch)
            if jq -e '.to==null' <<<"$cmd" >/dev/null; then
                jq -e '.from==[0.5,0.5] and .holdMs==40' <<<"$cmd" >/dev/null
                touch "$d/tap"
            else
                jq -e '.from==[0.5,0.8] and .to==[0.5,0.2]' <<<"$cmd" >/dev/null
            fi
            if [[ ${MODE:-} == uncertain ]]; then printf '\0\0\0\012{'; exit; fi ;;
        type) jq -e '.text=="hello test"' <<<"$cmd" >/dev/null ;;
        *) exit 2 ;;
    esac
    packet '{"ok":true}'
done
