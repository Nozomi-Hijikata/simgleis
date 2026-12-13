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
    bun run prettier --write src/dashboard

# Check formatting without modifying the working tree.
fmt-check:
    cargo fmt --all -- --check
    bun run prettier --check src/dashboard

# Check every Rust target and deny Clippy warnings.
lint:
    cargo check --locked --all-targets
    cargo clippy --locked --all-targets -- -D warnings

# Run the process-level simulator doubles. No Xcode required.
test:
    cargo test --locked
    python3 -m unittest discover -s tests -p "test_*.py"

# Run the optional Chromium suite with Python Playwright.
browser:
    cargo build --locked
    python3 tests/dashboard.py target/debug/simgleis

# Check the current project files, including new non-ignored files.
secrets:
    python3 scripts/scan.py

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

# Monitor existing lanes without launching the fixture.
dashboard *args:
    cargo run --locked --release -- dashboard {{args}}
