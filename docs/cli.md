# CLI and plan format

**Proposed v1** · [Example plan](../examples/two-lanes.json) · [Architecture](architecture.md)

## Commands

```sh
simgleis run PLAN [--jobs N] [--output DIR]
simgleis cleanup RUN_DIR
```

- `run` reads one UTF-8 JSON file. The default is two jobs. A positive integer limits concurrent lanes in this process. With one job, lanes run in declaration order.
- `--output` defaults to `./runs` relative to the caller. Create a unique child directory for each run, even for repeated invocations of the same plan.
- `cleanup` takes one specific run directory and retries unfinished device cleanup. Refuse a locked or malformed run. Leave all artifacts intact.

Use stdout for a human-readable summary and report path, stderr for live diagnostics prefixed by lane name, and `report.json` for automation.

## Plan fields

All fields are required except `launchArgs`. Reject unknown fields, unsupported versions and invalid steps before creating any simulator.

| Field | Meaning |
| --- | --- |
| `version` | Integer `1`. |
| `deviceType`, `runtime` | Exact installed CoreSimulator identifiers. Check availability with `xcrun simctl list devicetypes` and `xcrun simctl list runtimes`. The example identifiers are illustrative. |
| `app` | Path to a prebuilt Simulator .app directory. Resolve relative paths from the plan file's parent. |
| `bundleId` | Must match the app's CFBundleIdentifier. |
| `lanes` | Nonempty array of lane objects. |
| `lanes[].name` | Unique within the plan. Use 1–48 lowercase ASCII letters, digits, underscores or hyphens, starting with a letter. |
| `lanes[].launchArgs` | Array of literal strings passed to the app. Defaults to an empty array. |
| `lanes[].steps` | Nonempty ordered array. Each object contains exactly one operation. |

## Steps

| Example | Success condition |
| --- | --- |
| `{"waitFor":"buyer.open"}` | A fresh accessibility snapshot contains the exact, nonempty identifier. Poll every 250 ms for up to 10 seconds. |
| `{"tap":[0.5,0.5]}` | Dispatch one tap at normalized coordinates in the current screen orientation. The origin is top left. Both values must be in [0, 1]. |
| `{"screenshot":"cart"}` | Write a nonempty PNG to `<run>/buyer/cart.png` for the buyer lane. Use the lane naming rules and require unique screenshot names within a lane. |

Give boot readiness 120 seconds and other individual subprocesses 30 seconds by default. A shorter enclosing deadline always wins. On the first failure, skip remaining steps in that lane and begin cleanup. Never retry a tap after an uncertain result.

## Results

Write `report.json` atomically after workers finish. Keep a separate ownership journal for recovery. Screenshot paths are relative to the run directory. The following excerpt shows a lane that failed its third step.

```json
{
  "version": 1,
  "runId": "01JEXAMPLE",
  "lanes": [
    {
      "name": "buyer",
      "udid": "00000000-0000-0000-0000-000000000001",
      "status": "failed",
      "durationMs": 18740,
      "error": { "code": "wait_timeout", "step": 3, "identifier": "buyer.cart" },
      "screenshots": [],
      "cleanup": "passed"
    }
  ]
}
```

Include every lane in plan order. Status is `passed`, `failed` or `cancelled`. Use null for an unallocated UDID, no error or a failure outside a numbered step. Steps start at one. Cleanup is `passed`, `failed` or `unneeded`. A cleanup failure gets a separate `cleanupError` and does not overwrite the workflow result.

| Exit | Meaning, in descending precedence |
| --- | --- |
| 130 | Interrupted by Ctrl-C. |
| 2 | Invalid invocation, failed preflight or coordinator error such as an unwritable report. |
| 1 | A lane or cleanup operation failed, including unresolved device ownership. |
| 0 | All requested work and cleanup succeeded. |
