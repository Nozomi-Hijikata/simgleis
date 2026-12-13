#!/usr/bin/env bash
# Keep the original relative paths for Betterleaks path rules.
set -euo pipefail

tmp=$(mktemp -d "${TMPDIR:-/tmp}/simgleis-scan.XXXXXXXX")
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/files"
git ls-files -z --cached --others --exclude-standard |
    while IFS= read -r -d '' path; do
        [[ -f $path && ! -L $path ]] || continue
        if [[ $path == */* ]]; then
            mkdir -p "$tmp/files/${path%/*}"
        fi
        cp "./$path" "$tmp/files/$path"
    done
betterleaks dir --redact "$tmp/files"
