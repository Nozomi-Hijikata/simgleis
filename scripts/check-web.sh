#!/usr/bin/env bash
set -euo pipefail
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
(cd web && bun run --bun vite build --outDir "$tmp")
diff -qr crates/dashboard/src/dist "$tmp" || {
    echo 'Embedded dashboard differs from the sources. Run just web-build.' >&2
    exit 1
}
