---
name: simgleis
description: Create, validate, run and troubleshoot simgleis workflows for local iOS Simulators. Use for persistent agent lanes, worktree leases, simulator pooling, dashboard inspection, parallel UI checks, the buyer/seller demo, tap isolation, screenshot evidence, failed lanes or interrupted run cleanup.
---

# simgleis

For setup and demos, use the simgleis checkout containing Cargo.toml and bun.lock. Run persistent commands from the target app worktree to preserve the correct identity. Resolve external plan paths before changing directory. Use only a trusted local test build and test accounts.

## Operate a persistent lane

1. Read docs/lanes.md in the simgleis checkout. Build with `cargo build --release --locked` and expose its target/release directory on PATH. Use a stable, distinct `SIMGLEIS_AGENT` per agent sharing a worktree. Keep the identity consistent across shell calls.
2. In the target worktree, inspect `simgleis status` before `simgleis up`. Preserve existing user lanes. Use the same `--lane NAME` on every command when targeting a named lane. Never claim a different agent's identity to work around contention.
3. Install the prebuilt app with `simgleis install APP`, launch with `simgleis launch BUNDLE_ID`, and read `simgleis inspect`. Prefer `simgleis tap-id ID` for a unique enabled element. Verify the effect with `simgleis wait ID` and `simgleis screenshot`. Save the printed artifact path.
4. Leave persistent lanes available for follow-ups unless disposal was requested. Use a fresh lane name and `up --ephemeral` for a one-off check, then release it when done. For MCP pass `retention: "ephemeral"` to `up`. Use `up --persistent` to keep data beyond the default 24-hour grace period. Returning a device with `release --pool` erases its data. Avoid global prune or drain for a single-lane task.
5. Use `bun run demo --interactive` for a live two-device demo. Keep local dashboard URLs private. Share lanes only when requested. Report actual input and focus observations separately.

## Choose the smallest useful check

- **Plan review or Linux:** Run `bun run simgleis check PLAN` or `cargo run --locked -- check PLAN`. Run `cargo test --locked` for runner changes. Label these as offline checks. They cannot establish native input delivery.
- **First live run:** Confirm native arm64 macOS, full Xcode, an available iOS runtime, Rust 1.90+, Bun and jq 1.6+. Run `bun install --frozen-lockfile` when the local tools are missing. Use `bun run demo` to build and run the fixture. Use `bun run demo --prepare-only` if only a build is requested.
- **Reproduction:** Use `bun run demo --jobs 1` as a baseline or `bun run demo --stress` for 30 buyer and 35 seller taps. For an existing plan, use `bun run simgleis run PLAN --jobs 2 --output runs`. Preserve the exit code and exact run directory from this invocation.

## Prepare a custom scenario

Read docs/cli.md and examples/two-lanes.json in the checkout. Use `xcrun simctl list runtimes` and `xcrun simctl list devicetypes` for exact IDs. Supply a Simulator .app and its CFBundleIdentifier. Resolve app and slimProfile paths relative to the plan. Keep each lane independent with a unique name and separate backend state.

Use actual accessibility identifiers from the app. Wait for a scenario-specific element, tap at verified normalized coordinates, wait for the effect and save a named screenshot. Never invent identifiers or infer success from tap dispatch. Avoid automatic tap retries after uncertain delivery. Use stock services unless profiling is requested. Validate the edited plan before allocating devices.

## Inspect evidence

Run the bundled script relative to this skill directory. From the repository root, substitute the exact report path for REPORT.

```sh
bash .claude/skills/simgleis/scripts/report.sh REPORT --require-overlap
```

Omit the flag for serial runs. Inspect each relevant PNG visually. For the demo, check the buyer cart, seller inventory and expected counters. Report lane results, first failing step, artifact paths, cleanup and overlapping lane lifetimes. Overlapping worker intervals include setup and teardown. They do not prove simultaneous input or uninterrupted desktop focus.

## Recover narrowly

- Exit 2 indicates a usage, preflight or coordinator problem. Check the CLI message and docs/validation.md before changing the plan.
- For exit 1, inspect the failing lane's error and cleanupError separately. Confirm the expected target before a new run.
- On exit 130 or a crash, inspect the exact run directory. If cleanup is pending, retry with `bun run simgleis cleanup RUN_DIR` only for that trusted, inactive run. Leave mismatched ownership or missing UDIDs for manual review. Never shut down all devices, delete by prefix, or target the generic booted selector.
- Keep the original report and distinguish later recovery from the initial result. Redact secrets and personal data from shared output.
