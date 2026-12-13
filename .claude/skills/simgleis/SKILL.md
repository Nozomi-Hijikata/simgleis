---
name: simgleis
description: Create, validate, run and troubleshoot simgleis workflows for local iOS Simulators. Use for parallel UI checks, the buyer/seller demo, tap isolation, screenshot evidence, failed lanes or interrupted run cleanup.
---

# simgleis

Work from the simgleis checkout containing Cargo.toml, bun.lock and examples/two-lanes.json. Resolve paths to plans outside the checkout before changing directory. Use only a trusted local test build and test accounts.

## Choose the smallest useful check

- **Plan review or Linux:** Run `bun run simgleis check PLAN` or `cargo run --locked -- check PLAN`. Run `cargo test --locked` for runner changes. Label these as offline checks. They cannot establish native input delivery.
- **First live run:** Confirm native arm64 macOS, full Xcode, an available iOS runtime, Rust 1.90+, Bun, Node.js 22 or 24, and Python 3.9+. Run `bun install --frozen-lockfile` when the local tools are missing. Use `bun run demo` to build and run the fixture. Use `bun run demo --prepare-only` if only a build is requested.
- **Reproduction:** Use `bun run demo --jobs 1` as a baseline or `bun run demo --stress` for 30 buyer and 35 seller taps. For an existing plan, use `bun run simgleis run PLAN --jobs 2 --output runs`. Preserve the exit code and exact run directory from this invocation.

## Prepare a custom scenario

Read docs/cli.md and examples/two-lanes.json in the checkout. Use `xcrun simctl list runtimes` and `xcrun simctl list devicetypes` for exact IDs. Supply a Simulator .app and its CFBundleIdentifier. Resolve app and slimProfile paths relative to the plan. Keep each lane independent with a unique name and separate backend state.

Use actual accessibility identifiers from the app. Wait for a scenario-specific element, tap at verified normalized coordinates, wait for the effect and save a named screenshot. Never invent identifiers or infer success from tap dispatch. Avoid automatic tap retries after uncertain delivery. Use stock services unless profiling is requested. Validate the edited plan before allocating devices.

## Inspect evidence

Run the bundled script relative to this skill directory. From the repository root, substitute the exact report path for REPORT.

```sh
python3 .claude/skills/simgleis/scripts/report.py REPORT --require-overlap
```

Omit the flag for serial runs. Inspect each relevant PNG visually. For the demo, check the buyer cart, seller inventory and expected counters. Report lane results, first failing step, artifact paths, cleanup and overlapping lane lifetimes. Overlapping worker intervals include setup and teardown. They do not prove simultaneous input or uninterrupted desktop focus.

## Recover narrowly

- Exit 2 indicates a usage, preflight or coordinator problem. Check the CLI message and docs/validation.md before changing the plan.
- For exit 1, inspect the failing lane's error, helper.log and cleanupError separately. Confirm the expected target before a new run.
- On exit 130 or a crash, inspect the exact run directory. If cleanup is pending, retry with `bun run simgleis cleanup RUN_DIR` only for that trusted, inactive run. Leave mismatched ownership or missing UDIDs for manual review. Never shut down all devices, delete by prefix, or target the generic booted selector.
- Keep the original report and distinguish later recovery from the initial result. Redact secrets and personal data from shared output.
