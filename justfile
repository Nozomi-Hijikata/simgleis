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

# Format Rust and dashboard sources.
fmt:
    cargo fmt --all
    bun run prettier --write src/dashboard tests/*.mjs

# Check formatting without modifying the working tree.
fmt-check:
    if git ls-files --cached --others --exclude-standard -- '*.py' | grep .; then echo 'Use Bash for repository scripts' >&2; exit 1; fi
    for script in scripts/*.sh tests/*.sh .claude/skills/simgleis/scripts/*.sh; do bash -n "$script"; done
    cargo fmt --all -- --check
    bun run prettier --check src/dashboard tests/*.mjs

# Check every Rust target and deny Clippy warnings.
lint:
    cargo check --locked --all-targets
    cargo clippy --locked --all-targets -- -D warnings

# Run the process-level simulator doubles. No Xcode required.
test:
    cargo test --locked
    bash tests/commit_msg.sh
    bash tests/profile.sh

# Run the optional Chromium suite with Playwright.
browser:
    cargo build --locked
    bash tests/dashboard.sh target/debug/simgleis

# Check the current project files, including new non-ignored files.
secrets:
    bash scripts/scan.sh

# Check only staged additions for the pre-commit hook.
staged:
    if betterleaks stdin --help | grep -F -- '--git-diff' >/dev/null; then git diff --cached --no-ext-diff --no-textconv --no-color -U0 | betterleaks stdin --git-diff --redact; else betterleaks git --pre-commit --staged --redact; fi

# Run local checks without changing source files.
check: fmt-check lint secrets test

# Install the current checkout into Cargo's bin directory.
install:
    cargo install --locked --path .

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
