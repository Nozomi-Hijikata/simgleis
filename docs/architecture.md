# Architecture

**Proposal** · [Overview](../README.md) · [CLI contract](cli.md) · [Validation](validation.md)

Build a single Rust CLI with Cargo. Use Tokio for asynchronous child processes, a bounded set of worker tasks and cooperative cancellation. The coordinator joins workers after cleanup. Keep the scheduler and plan parser independent of macOS so they can run against fake drivers on Linux. Keep state local to a run so two shells can invoke simgleis independently.

## Ownership and ordering

A run is one invocation with an exclusive output directory. A lane is an ordered list of operations and owns one newly created simulator for its lifetime. A worker holds a concurrency slot from creation through cleanup.

```mermaid
flowchart TD
    P[Validated plan] --> S[Bounded scheduler]
    S --> A[Buyer worker]
    S --> B[Seller worker]
    A --> X[Simulator A]
    B --> Y[Simulator B]
    A --> R[Report writer]
    B --> R
```

The scheduler admits lanes in plan order up to the job limit. Each worker awaits one operation at a time. Workers share no current device, working filename, or input selection. Report writes may serialize for short periods. No shared lock spans a device operation.

For the first version, keep the entire workflow in one invocation. Persistent sessions, a daemon, physical devices, remote access, synchronized steps across lanes, and app compilation are out of scope. A shared backend, account, Metro server, or host port can still couple two apps. Supply distinct test data and endpoints through launch arguments where needed.

## Components

| Component | Responsibility |
| --- | --- |
| Plan loader | Decode and validate the complete plan, resolve paths and check tool capabilities before allocating devices. |
| Run coordinator | Allocate a unique run ID, acquire an exclusive run lock, schedule workers and aggregate results in plan order. |
| Device driver | Wrap `xcrun simctl` for create, boot, readiness, install, launch, capture, shutdown and deletion. |
| Input driver | Start or attach to the lane's local helper, verify its target, send taps and read accessibility snapshots. |
| Process runner | Pass argument arrays without a shell, drain both pipes concurrently, enforce deadlines and reap owned children. |
| Run store | Persist ownership records, step outcomes, artifacts and the final report using atomic file replacement. |

Keep the two drivers behind Rust traits. Test the scheduler with deterministic fakes and use the same public operations in the macOS integration test.

## Device lifecycle

1. Write an allocation intent containing the run ID, lane name and a random device name. Create a simulator with the exact device type and runtime from the plan.
2. Parse the returned UDID and persist it before boot. Pass this immutable identifier to every subsequent device operation. Never use `booted`, a display name, or the first available device as a fallback.
3. Boot and wait for readiness. Install the app, launch its bundle ID with the lane's arguments, and prepare the input driver if needed. Boot readiness alone says nothing about app readiness.
4. Execute steps in order. Poll fresh accessibility snapshots for a matching identifier. Send each tap once. A successful input command acknowledges dispatch only. A subsequent assertion verifies the effect.
5. On success, failure or cancellation, stop owned helper processes, shut down and delete the recorded device, and record the cleanup outcome. Release the worker slot after cleanup. Keep screenshots and logs.

### Input routing

Prototype with the [serve-sim CLI](https://github.com/EvanBacon/serve-sim#readme). Prefer a foreground helper scoped to one UDID with preview disabled. Capture the actual endpoint, verify the target and pass the UDID explicitly on every input and query. Clear inherited remote endpoint overrides. Reject ambiguous discovery or a mismatched device. Never kill an unrelated helper or send global keyboard or mouse events.

The [first experiment](validation.md) must establish whether helper discovery, binding and concurrent routing work for the selected version. If only a shared helper works, put it under the coordinator, require explicit per-request routing and repeat the isolation tests. Keep helper topology private to the driver.

### Cancellation and recovery

On interruption, stop admitting work, mark queued lanes cancelled, cancel active operations and allow bounded cleanup independent of the cancelled task. Give owned children a short termination grace period before forcing them to exit. Preserve the primary failure if cleanup also fails.

After a crash, `simgleis cleanup` acquires the same exclusive run lock and reconciles the journal with the device list. Only delete a device when both its recorded UDID and generated name match. Treat an already absent device as clean. Report ambiguous ownership for manual review, including a crash between creation and recording the UDID. Never delete by prefix or reuse a stored PID as proof of ownership.

## Resource policy

Start with two slots per invocation. Separate runs do not coordinate host capacity. Measure memory pressure, boot time and end-to-end time before raising the default. Keep [simslim](https://github.com/MobAI-App/simslim#readme) outside the initial execution path. If adopted, apply a named profile only to disposable devices before app installation, wait through any reboot, verify the profile and record it in the report. Reject profiles that disable services required by the scenario.

## Packaging

Use `license = "MIT"` in the future Cargo manifest. Resolve external tools at runtime and report missing capabilities before starting a run. Keep all integrations at the CLI boundary. Do not copy proprietary code or assets.

Before distributing a release, review the locked Rust dependency graph and applicable Apple terms. If distribution expands to include third-party code or binaries, review the exact versions and ship the required license texts, attribution and applicable NOTICE material. Identify modifications to Apache-licensed files. See the [Apache redistribution terms](https://www.apache.org/licenses/LICENSE-2.0#redistribution) and the [MIT license](https://opensource.org/license/mit).
