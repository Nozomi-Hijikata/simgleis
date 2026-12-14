set shell := ["bash", "-euo", "pipefail", "-c"]
export PATH := justfile_directory() + "/node_modules/.bin:" + env("PATH")

default:
    @just --list

# Install project dependencies and activate local Git hooks.
setup:
    rustup component add rustfmt clippy
    bun install --frozen-lockfile
    betterleaks version
    lefthook install

# Export shared types from the Rust protocol.
bindings:
    SIMGLEIS_EXPORT_TYPES=1 cargo test --locked -p protocol --features dashboard bindings

# Rebuild the checked-in console for cargo install.
web-build: bindings
    cd web && bun run --bun vite build

# Report and verify the gzip payload embedded by Cargo.
web-size:
    cargo test --locked -p dashboard --features dashboard assets::tests::bundle_size -- --exact --nocapture

# Detect stale assets without writing to the working tree.
web-check:
    bash scripts/check-web.sh

# Start Vite with HMR. Run just web-server in another terminal.
web-dev:
    cd web && bun run --bun vite

web-server:
    cargo run --locked -- dashboard --port 5174

# Run Vitest under Bun.
web-test:
    cd web && bun run --bun vitest run

# Format Rust and dashboard sources.
fmt:
    cargo fmt --all
    bun run --bun prettier --write tests tsconfig.json web/src/styles.css
    cd web && bun run --bun biome check --write .

# Check formatting without modifying the working tree.
fmt-check:
    if git ls-files --cached --others --exclude-standard -- '*.py' | grep .; then echo 'Use Bash for repository scripts' >&2; exit 1; fi
    for script in scripts/*.sh tests/*/*.sh .claude/skills/simgleis/scripts/*.sh; do bash -n "$script"; done
    cargo fmt --all -- --check
    bun run --bun prettier --check tests tsconfig.json web/src/styles.css
    cd web && bun run --bun biome check .

# Check every Rust target and deny Clippy warnings.
lint:
    cargo check --workspace --locked --all-targets
    cargo clippy --workspace --locked --all-targets -- -D warnings

# Type-check every TypeScript test and simulator double without emitting JS.
typecheck:
    bun run --bun tsc --noEmit
    cd web && bun run --bun tsc --noEmit

# Test the Rust core and React UI without a simulator.
unit: web-test
    cargo test --locked --workspace --lib --bins

# Exercise CLI, SQLite, transport and developer tools without a browser.
integration:
    cargo test --locked --test integration -- --test-threads=4
    TEST_DAEMON=0 bash tests/integration/transport.sh "${CARGO_TARGET_DIR:-target}/debug/simgleis"
    bash tests/integration/transport.sh "${CARGO_TARGET_DIR:-target}/debug/simgleis"
    bash tests/integration/benchmark.sh "${CARGO_TARGET_DIR:-target}/debug/simgleis"
    bash tests/integration/commit_msg.sh
    bash tests/integration/profile.sh

# Check documentation against the compiled stdio server without Xcode.
docs-check:
    cargo build --locked
    bun tests/integration/docs.ts "${CARGO_TARGET_DIR:-target}/debug/simgleis"

# Run the default browser-free test pyramid.
test: unit integration docs-check

# Exercise the real dashboard in Chromium against eight simulated devices.
e2e:
    cargo build --locked
    bash tests/e2e/dashboard.sh "${CARGO_TARGET_DIR:-target}/debug/simgleis"

alias browser := e2e

# Run the UIKit fixture on actual iOS Simulators on Apple Silicon.
e2e-native:
    bun run demo --stress

# Check the current project files, including new non-ignored files.
secrets:
    bash scripts/scan.sh

# Check only staged additions for the pre-commit hook.
staged:
    if betterleaks stdin --help | grep -F -- '--git-diff' >/dev/null; then git diff --cached --no-ext-diff --no-textconv --no-color -U0 | betterleaks stdin --git-diff --redact; else betterleaks git --pre-commit --staged --redact; fi

# Run local checks without changing source files.
check: fmt-check lint typecheck secrets test

# Include Chromium in the local checks.
check-all: check web-check e2e

# Install the current checkout into Cargo's bin directory.
install:
    cargo install --locked --path crates/cli

# Replace the installed CLI with the latest main, leaving the checkout untouched.
update:
    cargo install --locked --force --git https://github.com/Nozomi-Hijikata/simgleis.git --branch main simgleis

# Stage a local interactive demo. Pass a count or set SIMGLEIS_MAX_LANES for larger runs.
demo devices="2":
    bun run demo --interactive --devices {{quote(devices)}}

# Time one initial tap and N warm taps per disposable fixture lane.
bench devices="2" samples="20":
    bash scripts/bench.sh {{quote(devices)}} {{quote(samples)}}

# Monitor existing lanes without launching the fixture.
dashboard *args:
    cargo run --locked --release -- dashboard {{args}}

# Compare two benchmark reports. Negative latency deltas mean faster calls.
bench-compare baseline candidate:
    jq -L scripts -s -f scripts/compare.jq {{quote(baseline)}} {{quote(candidate)}}

# Summarize recent local operations, optionally filtered by lane.
[positional-arguments]
stats *args:
    cargo run --locked --quiet -- stats "$@"

# Export recent local operations for Perfetto or Chrome's trace viewer.
[positional-arguments]
trace *args:
    mkdir -p build; file=$(mktemp build/trace.XXXXXXXX); cargo run --locked --quiet -- trace "$@" >"$file"; mv "$file" "$file.json"; echo "$file.json"

# Sample an optimized CLI invocation with Samply on macOS or perf on Linux.
[positional-arguments]
profile *args="dashboard":
    bash scripts/profile.sh record "$@"

# Inspect the recording directory printed by just profile.
profile-report directory:
    bash scripts/profile.sh report {{quote(directory)}}

# Pool raw samples across matching runs. The resulting JSON supports bench-compare.
[positional-arguments]
bench-summary +reports:
    jq -L scripts -s -f scripts/summary.jq -- "$@"

# Capture browser latency, stream counters and server CPU/RSS on isolated lanes.
bench-dashboard devices="8":
    bash scripts/bench-dashboard.sh {{quote(devices)}}

alias bench-startup := bench-dashboard
alias bench-video := bench-dashboard
alias bench-memory := bench-dashboard
alias bench-idle := bench-dashboard

# Compare verified taps at four hold durations using fresh helpers per run.
bench-input devices="2" samples="12":
    for ms in 40 25 16 8; do SIMGLEIS_TAP_MS=$ms bash scripts/bench.sh {{quote(devices)}} {{quote(samples)}}; done

# Compare release executables with and without the embedded console.
bench-size: web-size
    cargo build --locked --release --no-default-features
    wc -c < "${CARGO_TARGET_DIR:-target}/release/simgleis" | awk '{print "CLI-only bytes", $1}'
    cargo build --locked --release
    wc -c < "${CARGO_TARGET_DIR:-target}/release/simgleis" | awk '{print "Default bytes", $1}'

# Sample the browser and mock helpers at each concurrency level.
bench-scale samples="20":
    for count in 1 2 4 8 16; do BENCH_SAMPLES={{quote(samples)}} bash scripts/bench-dashboard.sh "$count"; done

# Persist a time series every 30 seconds during sustained video.
bench-soak devices="8" seconds="1800":
    BENCH_SECONDS={{quote(seconds)}} bash scripts/bench-dashboard.sh {{quote(devices)}}

# Compare release build time and binary size with separate compilation profiles.
bench-build:
    bash scripts/bench-build.sh

# Compare HTML image decoding with a worker and transferable bitmaps.
bench-decode:
    bun tests/e2e/decode.ts

# Compare agent response sizes on a fixed accessibility list.
bench-agent:
    bash scripts/bench-agent.sh

# Measure one persistent MCP connection against isolated simulator doubles.
bench-mcp:
    bash scripts/bench-mcp.sh renew 1

bench-mcp-parallel lanes="3":
    bash scripts/bench-mcp.sh renew {{quote(lanes)}}

bench-observe lanes="1":
    bash scripts/bench-mcp.sh observe {{quote(lanes)}}

bench-daemon lanes="3":
    bash scripts/bench-mcp.sh daemon {{quote(lanes)}}

# Measure concurrent MCP observe and verified taps on disposable fixtures.
bench-agent-loop lanes="3":
    bash scripts/bench-mcp.sh loop {{quote(lanes)}}

# Measure real AX reads, verified input and shared Live on a disposable iPhone.
bench-native:
    bash scripts/bench-native.sh

# Fail on incomplete reports, mismatched hosts, excess work or timing regressions.
bench-native-compare baseline candidate:
    jq -s -f scripts/native-check.jq {{quote(baseline)}} {{quote(candidate)}}

# Count grid work against deterministic layouts on any host. Also runs in just test.
bench-native-grid:
    cargo test --locked -p native --lib grid::tests::probe_budgets_and_hit_parity -- --exact --nocapture
