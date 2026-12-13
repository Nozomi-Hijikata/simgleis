# Measuring performance

[Overview](../README.md) · [Development](development.md) · [Validation](validation.md)

Use the built-in statistics to locate a slow operation, reproduce it with a fixture and compare timings on the same Mac. Record the runtime, device type, OS, tool versions, concurrent load and whether a dashboard was streaming.

## Operation history

```sh
simgleis stats
simgleis stats --lane buyer --limit 200
simgleis trace --lane buyer > buyer.trace.json
```

From a checkout, `just stats` runs the same query and `just trace` writes a new file under `build/`. Both accept `--lane` and `--limit`. The default window is the last 1,000 completed operations, filtered by lane first. The maximum is 10,000.

Statistics group by lane name, command and origin. Reusing a name includes older leases in that group. Counts include failures. Nearest-rank p50, p95 and maximum durations use successful samples only and are null if every call failed. Durations cover the operation after CLI startup and registry initialization. A tap with a wait includes verification. Dashboard live-connect measures subscription setup through the helper response headers. The FPS badge measures JPEG decoding in the browser.

The shared registry holds the latest 10,000 operations across clients. Each row records the lane name, origin, operation, process ID, start time, duration and success flag. Screen contents, command arguments, coordinates and error messages are excluded. Anyone with access to the registry can read this history. Set `SIMGLEIS_STATS=0` on a command or dashboard to skip history writes. Batch reports remain in their run directories.

## Repeatable fixture benchmark

```sh
just setup
just bench 2 20
# After a change, run the same benchmark again.
just bench 2 20
just bench-compare build/bench-FIRST/report.json build/bench-SECOND/report.json
```

Replace FIRST and SECOND with the printed directory suffixes. The default is two lanes and 20 warm samples each. Use 1 to 999 samples. The demo builds the release binary and fixture, creates temporary lanes, waits for the initial counter and issues CLI taps concurrently across lanes. Each lane has a separate first tap with the helper already started. Subsequent taps reuse the input connection. The final counter must equal one plus the requested sample count. The exit handler releases the demo lanes.

- `report.json` contains wall-clock milliseconds for full CLI invocations, including startup, device checks, acknowledgements and trace writes. It includes revision, host OS and architecture, device type, runtime and individual warm samples.
- `trace.json` contains Chrome Trace Event spans in microseconds. Open it locally with a compatible viewer such as Perfetto. Expand a tap to separate device verification, helper connection and dispatch. The benchmark writes temporary per-lane JSONL and timing files alongside the report. Its measurements bypass the SQLite operation history.
- `bench-compare` checks device type, runtime, sample count and lane count. It compares the median first tap across lanes and the pooled warm p50 and p95. Negative deltas mean lower latency. A zero baseline has no percentage delta.

Keep both revisions on the same hardware. Alternate runs to check variance and inspect failed runs separately. Tap timings stop before a visible UI change may appear. Verify the fixture on screen before drawing conclusions about perceived latency.

## CPU profiles and detailed spans

```sh
cargo install samply --locked
just profile dashboard
# Stop the dashboard after reproducing the issue.
samply load build/profile.EXAMPLE/profile.json.gz
```

Use the exact path printed by the recipe (under `build/profile.*/`). The profiling build keeps debug information with release optimizations. Pass other CLI arguments to `just profile` to record a different command. The command runs normally, including any simulator changes it requests. Sampling requires OS profiling permissions. Profiling a dashboard does not attach to existing supervisors or the browser.

For detailed operation spans without a CPU sampler, set `SIMGLEIS_TRACE_FILE` to a writable JSONL file for a command or dashboard. The file is append-only. Use a fresh path for each experiment.

```sh
SIMGLEIS_TRACE_FILE=run.jsonl simgleis dashboard
jq -s '{traceEvents:sort_by(.ts)}' run.jsonl > run.trace.json
```
