#!/usr/bin/env bash
set -euo pipefail

tmp=$(mktemp -d "${TMPDIR:-/tmp}/simgleis-commit.XXXXXXXX")
trap 'rm -rf "$tmp"' EXIT
file="$tmp/message with spaces"

check() {
    local expected=$1 actual=0
    printf '%s' "$2" > "$file"
    bash scripts/commit_msg.sh "$file" 2>"$tmp/error" || actual=$?
    if [[ $actual != "$expected" ]]; then
        printf 'Expected exit %s, got %s for %q\n' "$expected" "$actual" "$2" >&2
        cat "$tmp/error" >&2
        exit 1
    fi
}

for line in 'fix: stop the helper' 'perf(sim-io): reuse captures' \
    'feat(cli)!: rename a flag' 'feat!: change the default' "Merge branch 'main'" \
    'Revert "fix: stop the helper"' 'fixup! feat: add a lane' 'squash! old title' \
    'amend! old title' $'docs: update the CLI\r\n\r\nBody.'; do
    check 0 "$line"
done

for line in '' 'update stuff' 'FIX: uppercase' 'feat(): empty scope' \
    'fix(Lanes): invalid scope' 'docs:no space' 'foo: unknown' 'fix:  extra space' \
    'feat: ' 'docs: trailing period.' 'fix: trailing space ' $'bad\nfix: valid body'; do
    check 1 "$line"
done
echo 'Commit subject checks passed'
