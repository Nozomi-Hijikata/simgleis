# Batch CLI and plan format

For persistent devices and the dashboard, see [interactive commands](lanes.md).

**Plan v1** · [Example plan](../examples/two-lanes.json) · [Architecture](architecture.md)

## Commands

```sh
simgleis check PLAN
simgleis run PLAN [--jobs N] [--output DIR]
simgleis cleanup RUN_DIR
```

- `check` validates the JSON and plan rules offline. It does not check file existence or installed tools.
- `run` reads one UTF-8 JSON file. The default is two jobs, subject to available host capacity. A positive integer limits concurrent lanes in this process. With one job, lanes run in declaration order.
- `--output` defaults to `./runs` relative to the caller. Create a unique child directory for each run, even for repeated invocations of the same plan.
- `cleanup` takes one specific run directory and retries unfinished device cleanup. Refuse a locked or malformed run. Leave all artifacts intact.

Use stdout for a human-readable summary and report path, stderr for live diagnostics prefixed by lane name, and `report.json` for automation.

## Plan fields

All fields are required except `syncTimeoutMs`, `launchArgs`, `slimProfile` and `requires`. Reject unknown fields, unsupported versions and invalid steps before creating any simulator.

| Field | Meaning |
| --- | --- |
| `syncTimeoutMs` | Deadline per await or barrier in milliseconds, 1–600000. Defaults to 30000. |
| `version` | Integer `1`. |
| `deviceType`, `runtime` | Exact installed CoreSimulator identifiers. Check availability with `xcrun simctl list devicetypes` and `xcrun simctl list runtimes`. The example identifiers are illustrative. |
| `app` | Path to a prebuilt Simulator .app directory. Resolve relative paths from the plan file's parent. |
| `bundleId` | Must match the app's CFBundleIdentifier. |
| `lanes` | Nonempty array of lane objects. |
| `lanes[].name` | Unique within the plan. Use 1–48 lowercase ASCII letters, digits, underscores or hyphens, starting with a letter. |
| `lanes[].launchArgs` | Array of literal strings passed to the app. Defaults to an empty array. |
| `lanes[].steps` | Nonempty ordered array. Each object contains exactly one operation. |

## Optional slimming

Install [simslim](https://github.com/MobAI-App/simslim) separately for this feature. To opt in, add these top-level fields to a plan, using a real profile relative to the plan file.

```json
{
  "slimProfile": "profiles/local.json",
  "requires": ["push", "storekit"]
}
```

The runner applies the profile to each freshly booted simulator with `simslim on UDID --no-reboot --profile FILE`, runs `verify` and then `doctor` for any listed requirements. A nonzero result fails the lane before app installation. The external CLI validates profile contents. Omit both fields for normal runs. See the [profile format](https://github.com/MobAI-App/simslim#readme).

## Steps

| Example | Success condition |
| --- | --- |
| `{"signal":"ordered"}` | Publish a named event once per run. Later waits also see it. |
| `{"await":"ordered"}` | Pause until the named signal is published. Multiple lanes can wait for one signal. |
| `{"barrier":"ready"}` | Wait until all lanes declaring this barrier have arrived. |
| `{"waitFor":"buyer.open"}` | A fresh accessibility snapshot contains the exact, nonempty identifier. Retry on new frames or after 250 ms, for up to 10 seconds. |
| `{"tap":[0.5,0.5]}` | Dispatch one tap at normalized coordinates in the current screen orientation. The origin is top left. Both values must be in [0, 1]. |
| `{"screenshot":"cart"}` | Write a nonempty PNG to `<run>/buyer/cart.png` for the buyer lane. Use the lane naming rules and require unique screenshot names within a lane. |

Give boot readiness, app installation and profile application 120 seconds each and other individual subprocesses 30 seconds by default. A shorter enclosing deadline always wins. On the first failure, skip remaining steps in that lane and begin cleanup. Never retry a tap after an uncertain result.

## Synchronize lanes

[The synchronized example](../examples/synchronized.json) waits for both apps to become ready, lets the buyer open the cart, then lets the seller open inventory. The buyer waits for a confirmation signal before capturing its screen. Use `simgleis check examples/synchronized.json` offline. Adjust the device, runtime and app for the host before running with `--jobs 2`.

Use lane naming rules for events. Declare each signal exactly once. Each named barrier must appear in at least two lanes and at most once in each. The checker rejects unknown signals and cyclic dependencies. A signal coordinates test steps only. Verify backend effects with an app-specific assertion.

All lanes containing synchronization steps start as one group. Both the job limit and available capacity must fit the entire group before device creation. If one participant fails, remaining active participants are cancelled and cleaned up. Independent lanes continue. Report order follows the plan. Place a final barrier after assertions if every device must remain available until the last assertion completes.

## Results

Write `report.json` atomically after workers finish. Keep a separate ownership journal for recovery. Screenshot paths are relative to the run directory. The following excerpt shows a lane that failed its third step.

```json
{
  "version": 1,
  "runId": "137d543d-598d-4bda-b45f-bb5bbd0ede91",
  "lanes": [
    {
      "name": "buyer",
      "udid": "00000000-0000-0000-0000-000000000001",
      "status": "failed",
      "startedMs": 12,
      "durationMs": 18740,
      "error": { "code": "wait_timeout", "step": 3, "identifier": "buyer.cart" },
      "screenshots": [],
      "cleanup": "passed"
    }
  ]
}
```

The report includes every lane in plan order. `startedMs` is the offset from scheduler start, or null if never admitted. `durationMs` includes cleanup. Status is `passed`, `failed` or `cancelled`. Use null for an unallocated UDID, no error or a failure outside a numbered step. Steps start at one. Cleanup is `passed`, `failed` or `unneeded`. A cleanup failure gets a separate `cleanupError` and does not overwrite the workflow result.

| Exit | Meaning, in descending precedence |
| --- | --- |
| 130 | Interrupted by SIGINT or SIGTERM. |
| 2 | Invalid invocation, failed preflight or coordinator error such as an unwritable report. |
| 1 | A lane or cleanup operation failed, including unresolved device ownership. |
| 0 | All requested work and cleanup succeeded. |
