#!/usr/bin/env bash
# Keep the hook compatible with the Bash 3.2 shipped on macOS.
set -euo pipefail

subject=''
IFS= read -r subject < "${1:?expected a Git message file}" || [[ -n $subject ]]
subject=${subject%$'\r'}

generated='^(Merge .+|Revert ".+"|(fixup|squash|amend)! .+)$'
types='(feat|fix|perf|refactor|docs|test|build|ci|chore|style|revert)'
scope='(\([a-z0-9]+(-[a-z0-9]+)*\))?'
description='[^[:space:]](.*[^[:space:]])?'
pattern="^${types}${scope}!?: ${description}$"

if [[ $subject =~ $generated ]] || [[ $subject =~ $pattern && $subject != *. ]]; then
    exit 0
fi
echo "Expected a Conventional Commit subject, e.g. 'fix(lanes): release expired helpers'. See AGENTS.md." >&2
exit 1
