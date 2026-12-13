#!/usr/bin/env bash
# Check one v1 report offline. Exit 1 for failed checks, 2 for malformed input.
set -euo pipefail
invalid() { echo "$*" >&2; exit 2; }

require=false file=''
for arg in "$@"; do
    case "$arg" in
        --require-overlap) require=true ;;
        *) [[ -z $file ]] || invalid "Expected one report"; file=$arg ;;
    esac
done
[[ -f $file ]] || invalid "Usage: bash report.sh REPORT [--require-overlap]"
cd "$(dirname "$file")" || exit 2
file="./${file##*/}"
summary=$(jq -es '
    def name: type=="string" and test("^[a-z][a-z0-9_-]{0,47}\\z");
    def ms: type=="number" and .>=0 and floor==.;
    if length!=1 then error("Expected a single report") else .[0] end |
    if .version!=1 or (.lanes|type)!="array" or (.lanes|length)==0 then error("Expected a nonempty v1 report") else .lanes end |
    if all(.[];
        (.name|name) and (.screenshots|type=="array") and
        (.startedMs==null or ((.startedMs|ms) and (.durationMs|ms))) and
        (.udid==null or (.udid|test("^[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}\\z"))) and
        (.name as $n | all(.screenshots[]; test("^"+$n+"/[a-z][a-z0-9_-]{0,47}\\.png\\z"))))
    then . else error("Invalid lane, UDID, timing or screenshot path") end |
    [.[].udid | select(.!=null) | ascii_downcase] as $ids |
    (reduce (sort_by(.startedMs)[] | select(.startedMs!=null)) as $l
      ({last:0,overlap:0};
       ($l.startedMs+$l.durationMs) as $end |
       .overlap=([.overlap,([.last,$end]|min)-$l.startedMs]|max) |
       .last=([.last,$end]|max))) as $time |
    {lanes:., overlap:$time.overlap, distinct:(($ids|unique|length)==length),
     passed:all(.[]; .status=="passed" and .cleanup=="passed")}' "$file") || exit 2
jq -r '.lanes[] | [.name,.status,"step",(.error.step // "-"),"cleanup",.cleanup] | @tsv' <<< "$summary"
while IFS= read -r path; do
    [[ -n $path ]] || continue
    [[ ! -L ${path%/*} && ! -L $path && -f $path ]] || invalid "Unexpected artifact $path"
    [[ $(od -An -tx1 -N8 "$path" | tr -d '[:space:]') == 89504e470d0a1a0a ]] || invalid "Invalid PNG header in $path"
    echo "  $PWD/$path"
done <<< "$(jq -r '.lanes[].screenshots[]' <<< "$summary")"
jq -r '"Largest pairwise lane overlap (ms) \(.overlap)"' <<< "$summary"
if ! jq -e '.distinct' <<< "$summary" >/dev/null; then echo "Missing or duplicate UDID" >&2; exit 1; fi
jq -e --argjson require "$require" '.passed and (($require|not) or .overlap>0)' <<< "$summary" >/dev/null
