# Measuring performance

[Overview](../README.md) · [Development](development.md) · [Validation](validation.md)

Use the built-in statistics to locate a slow operation, reproduce it with a fixture and compare timings on the same machine. Record the runtime, device type, OS, tool versions, concurrent load and whether a dashboard was streaming.

## MCP round trips

```sh
just bench-mcp
just bench-mcp-parallel 3
just bench-observe 3
just bench-daemon 3
BENCH_DAEMON=1 BENCH_SAMPLES=100 just bench-observe 3
```

These commands use isolated simulator doubles on every platform. They time a persistent stdio connection after three warm-up rounds. The parallel cases send one request per lane and wait for all replies. The default is 30 measured rounds. The MCP and observe recipes run directly by default. The daemon recipe measures renewals through the local runtime. Set `BENCH_BINARY` to compare an existing release executable.

Each run writes raw round times, p50/p95/p99 in milliseconds, mean response bytes and the number of external tool double invocations during measured rounds to `build/mcp.*/report.json`. Bun reports CPU microseconds and peak RSS for the MCP child over its lifetime, including warm-up. A separately started daemon is outside those resource counters. Compare wall times on the same host. Use native input benchmarks to assess Simulator latency.

## Native driver regression checks

```sh
just bench-native-grid
BENCH_SAMPLES=20 just bench-native
just bench-native-compare build/native.OLD/report.json build/native.NEW/report.json
```

**Every host.** `just test` runs the same grid budgets as `just bench-native-grid`. These synthetic layouts count visited points on a 402 × 874 point screen and compare ordered hits against all 351 points. Empty, toolbar, keyboard and dense layouts allow at most 145, 180, 225 and 351 probes. The first pass must cover at least 78% of all integer placements of an isolated [44 × 44 point control](https://developer.apple.com/design/human-interface-guidelines/buttons) on that screen. Tests also verify backward expansion, duplicate suppression and coverage of the far edge on large screens within 585 points. The portable benchmark tests inject invalid reports and regressions into the [comparison script](../scripts/native-check.jq).

**Apple Silicon.** `just bench-native` builds the release binary and a disposable buyer app with Xcode. It needs one free lane and jq. The script uses direct execution to keep other daemon sessions out of the measurement. It releases its own lane on exit. Use `BENCH_DEVICE` and `BENCH_RUNTIME` to pin identifiers. The default is 10 samples, with a supported range of 5–100. Use at least 20 for p95 comparisons.

1. Warm the Rust worker once per mode. Check that a missing ID still triggers hit testing.
2. Alternate adaptive and exhaustive reads on the same unchanged app. Check the exact normalized result, masking only clock labels in the status bar. Record tree walk time, grid time, total wall time and actual hit tests. Grid time includes final normalization. Each sample records the translator requests made by the tree walk (`walkRequests`) and by the entire successful observation (`requests`). A hit test can trigger additional requests for the element it finds. Check a fresh presence-only read for the existing button with zero hit tests.
3. Open two subscribers to one Live feed. Measure first JPEG time separately. For each 40 ms tap, record dispatch completion, the first changed JPEG observed after dispatch and verification of the exact next counter. A frame can show a pressed state before the app updates. Counter verification establishes the effect. The benchmark never repeats a failed tap.
4. Inspect `build/native.*/report.json` and `load.txt`. No screen contents are saved in the report. Each pair must agree, all taps must be verified and adaptive probes must stay within 65% of exhaustive probes on this fixture. The process exits nonzero on failure.

**Comparison.** Use clean revisions on the same Mac under comparable load. The comparator requires matching OS and architecture, Xcode, device type, runtime and sample count. It recomputes nearest-rank p50 and p95 from the raw samples. Any increase in either probe percentile fails. A timing percentile fails above 1.2 times its baseline plus 5 ms. These are review thresholds for this benchmark. Repeat a failing comparison with alternating revisions to distinguish host contention from a persistent change. The first Live frame is a single cold measurement outside the percentile gate.

For the complete agent path, also run [the MCP loop](#end-to-end-agent-loop). It includes command scheduling, lease checks, AX targeting and the returned observation. A presence-only sample cannot substitute for this measurement.

## End-to-end agent loop

```sh
BENCH_SAMPLES=40 just bench-agent-loop 3
```

On Apple Silicon with Xcode, run this from a checkout after `just setup`. The command builds the UIKit fixture and stages temporary buyer and seller lanes one at a time. Set `BENCH_SETUP_JOBS=2` to stress parallel cold starts. Each lane waits up to 60 seconds for an actionable button. Setup concurrency never changes the number of simultaneous requests in measured rounds. It uses the current registry and capacity limits, then releases only the staged lanes. Stop an older daemon before switching builds. Stopping it disconnects its dashboards. Linux runs the same MCP workload against isolated test doubles.

On Linux, use `BENCH_AX_DELAY_MS=75 BENCH_SAMPLES=30 just bench-agent-loop 3` to delay the visible counter after each tap. The fixture emits frames every 60 ms. Compare with the default zero delay to separate waiting time from immediate checks. The report records `mockAxDelayMs`. This setting does not affect native Simulator runs.

One client sends concurrent `observe` requests and checks the expected button on each lane. It sends concurrent `tap_id` calls with `waitFor` set to the next counter value. A round ends when all counters have advanced and all calls report a changed tree. Three warm-up rounds contribute to verified tap counts and are excluded from latency percentiles. Boot and installation are outside the timed region.

The daemon is enabled by default for this workload. Set `BENCH_DAEMON=0` to measure direct execution. Reports use `build/loop-*/report.json` on macOS and `build/mcp.*/report.json` on Linux. Compare the same backend, lane count and tap duration. Tool counts only cover the Linux doubles.

## Operation history

```sh
simgleis stats
simgleis stats --lane buyer --limit 200
simgleis stats --operation tap-id --limit 100
simgleis stats --origin mcp --last-secs 300 --all-lanes --sort p95
simgleis trace --succeeded --min-ms 250
simgleis trace --failed --lane buyer
simgleis trace --lane buyer > buyer.trace.json
```

From a checkout, `just stats` runs the same query and `just trace` writes a new file under `build/`. Both accept `--lane`, `--operation` (exact name), `--failed` and `--limit`. Filters apply before the limit. The default window is the last 1,000 completed operations, filtered by lane first. The maximum is 10,000.

Use `--origin` for an exact client name, `--pid` for the recording process (often the shared daemon), `--last-secs` for start time and `--min-ms` for an inclusive duration floor. Choose either `--succeeded` or `--failed` to restrict outcomes. These filters apply to both commands before limiting rows.

For `stats`, use `--all-lanes` to pool the selected samples across lanes (`lane: null`). Use `--sort p95|total|count|failures` for descending order, missing values last. Each group reports a fractional `failureRate`, `failedP95Ms` for failures alone and `totalMs` summed over both outcomes. Overlapping calls contribute independently.

Statistics group by lane name, command and origin. Reusing a name includes older leases in that group. Counts include failures. Nearest-rank p50, p95, p99 and maximum durations use successful samples only and are null if every call failed. Durations cover the operation after CLI startup and registry initialization. A tap with a wait includes verification. Dashboard live-connect measures subscription setup through the helper response headers. The FPS badge measures JPEG decoding in the browser.

The shared registry holds the latest 10,000 operations across clients. Each row records the lane name, origin, operation, process ID, start time, duration and success flag. Screen contents, command arguments, coordinates and error messages are excluded. Anyone with access to the registry can read this history. Set `SIMGLEIS_STATS=0` on a command or dashboard to skip history writes. Batch reports remain in their run directories.

## Repeatable fixture benchmark

```sh
just setup
just bench 2 20
# After a change, run the same benchmark again.
just bench 2 20
just bench-compare build/bench-FIRST/report.json build/bench-SECOND/report.json
```

On macOS the benchmark runs the UIKit fixture on real iOS Simulators. Linux runs the release CLI, SQLx registry, supervisor and WebSocket transport against isolated process doubles. It requires Bash, jq, Git, Rust and Bun with the locked dependencies. Bun runs the TypeScript helper directly. The helper double includes a synthetic input response. Linux results measure the local orchestration path and cannot establish native Simulator latency. The Linux harness supports 1 to 16 devices.

Replace FIRST and SECOND with the printed directory suffixes. The default is two lanes and 20 warm samples each. Use 1 to 999 samples. The demo builds the release binary and fixture, creates temporary lanes, waits for the initial counter and issues CLI taps concurrently across lanes. Each lane has a separate first tap with the helper already started. Subsequent taps reuse the input connection. The final counter must equal one plus the requested sample count. The exit handler releases the demo lanes.

- `report.json` contains wall-clock milliseconds for full CLI invocations, including startup, device checks, acknowledgements and trace writes. It includes revision, host OS and architecture, device type, runtime and individual warm samples.
- `trace.json` contains Chrome Trace Event spans in microseconds. Open it locally with a compatible viewer such as Perfetto. Expand a tap to separate device verification, helper connection and dispatch. The benchmark writes temporary per-lane JSONL and timing files alongside the report. Its measurements bypass the SQLite operation history.
- `bench-compare` checks backend, profiling mode, device type, runtime, sample count and lane count. It compares the median first tap across lanes and the pooled warm p50 and p95. Negative deltas mean lower latency. A zero baseline has no percentage delta.

Keep both revisions on the same hardware. Alternate runs to check variance and inspect failed runs separately. Tap timings stop before a visible UI change may appear. Verify the fixture on screen before drawing conclusions about perceived latency.

## CPU profiles and detailed spans

Use the same recipes on both platforms. Install Samply on macOS with `cargo install samply --locked`. On Linux install your distribution's perf package (for example `linux-perf` on Debian). Verify with `perf version`.

```sh
just profile bench 2 20
just profile dashboard
# Use the directory printed by the recording command.
just profile-report build/profile.EXAMPLE
```

| Platform | Recording | Inspection |
| --- | --- | --- |
| macOS | Samply writes `profile.json.gz` | `samply load` |
| Linux | perf records user CPU time with DWARF call stacks in `perf.data` | `perf report --stdio` |

The profiling build retains debug information and symbols with release optimizations. Set `SIMGLEIS_PROFILE_HZ` to override the default 997 Hz. Pass a CLI command to record that invocation, or use `bench` to profile the benchmark harness including setup and cleanup. The command runs normally, including any simulator changes it requests. Stop the dashboard with Ctrl-C after reproducing the issue. Existing supervisors and browser processes are outside that recording.

A restricted Linux kernel may return an empty recording even if perf exits successfully. The recipe checks for samples and fails in this case. Use a host with profiling permissions or continue with `just bench` and the JSON traces. Compare profiled runs separately because sampling changes the workload.

For detailed operation spans without a CPU sampler, set `SIMGLEIS_TRACE_FILE` to a writable JSONL file for a command or dashboard. The file is append-only. Use a fresh path for each experiment.

```sh
SIMGLEIS_TRACE_FILE=run.jsonl simgleis dashboard
jq -s '{traceEvents:sort_by(.ts)}' run.jsonl > run.trace.json
```

## Comparing repeated runs

Alternate the order of two builds on the same host. Keep the lane count, warm samples and profiling settings fixed. Collect each revision's report files in its own directory. Pool the original samples to avoid averaging percentiles.

```sh
just bench-summary before/*/report.json > before.json
just bench-summary after/*/report.json > after.json
just bench-compare before.json after.json
```

The summary includes per-run medians and p95s, the pooled metrics and sample count. It rejects duplicate lane sets and mixed revisions or host identifiers. Compare equal numbers of runs. A dirty Git label cannot distinguish edits to the same checkout, so record the exact builds separately.

## Browser and distribution benchmarks

Run `just bench-dashboard 8` from the checkout. Set `CHROMIUM` to an installed Chromium executable or install the Playwright browser. Both macOS and Linux use isolated process doubles and the real release server. Choose 1–16 lanes. The report is written to `build/dashboard.*/report.json`. The aliases `bench-startup`, `bench-video`, `bench-memory` and `bench-idle` run this same scenario so the samples are comparable.

- Startup measures navigation through the last Grid tile becoming visible. First and all frame times start at navigation and include automatic Live startup. A single lane opens in Detail before the benchmark switches to Grid. The idle sample runs last with Live off and refresh set to Manual. Startup retries and reconnects during a quick Grid–Detail round trip are reported separately.
- FPS counts received frames per tile over two seconds. Sequence gaps count skipped mock JPEGs, including deliberate backpressure. Frame age is measured at Playwright receipt using the synthetic producer timestamp.
- Five synchronized center taps alternate the screens between white and black. Set BENCH_SAMPLES to choose 1–999 taps. The report includes raw samples and nearest-rank p50, p95 and p99. Use at least 100 samples to study the tail. ACK time ends when all replies appear in the UI. Change time ends when every image yields the changed pixel in a canvas read. Both include browser automation overhead. These are synthetic results and do not measure native display presentation.
- CPU and RSS sample the server via ps. CPU averaging depends on the OS. Linux also reports voluntary context switches across server threads during a one-second idle window when procfs is available. This is a scheduling proxy, not a hardware wakeup count.

Run `just bench-input 2 12` to exercise 40, 25, 16 and 8 ms touch durations with fresh driver sessions. `SIMGLEIS_TAP_MS` accepts integer values from 8 to 100 for the direct touch transport. The driver host inherits this setting on startup. Restart the daemon after changing it. The default remains 40 ms. Compare recognition rates on native apps before shortening it. Each CLI report includes the hold duration. Failed mock benchmarks retain helper logs alongside the report directory.

Run `just bench-size` to compare release executables for the same target. The last build uses the default dashboard feature. Run `cargo test --locked --no-default-features` to exercise the CLI-only configuration.

### Compare dashboard workloads

| Recipe | Measurement |
| --- | --- |
| `just bench-scale 20` | Repeat the dashboard scenario with 1, 2, 4, 8 and 16 mock devices, 20 taps each. |
| `just bench-soak 8 1800` | Stream for 30 minutes. Save RSS, renderer CPU time, JS heap and frame counts every 30 seconds in `trend.json`. |
| `just bench-decode` | Compare image decode and draw with a worker transferring ImageBitmaps. Alternate 50 measured samples per path after warmup on a synthetic 1170 × 2532 JPEG. |
| `just bench-build` | Build four fresh targets (strip debug info, strip all symbols, add ThinLTO, then use a single codegen unit) and save profile, elapsed seconds and executable bytes in `build/profiles.*/results.tsv`. |

Recovery starts when the simulated outage ends and finishes when all tiles report Live. The streaming CPU percentage uses Chromium renderer CPU time over the sampling window and can exceed 100% across cores. The JS heap excludes native image buffers. Sequence gaps include intentional pacing. Compare runs on the same host with the same browser. Use `just bench` on macOS for native CLI measurements.

Release builds strip symbols and use ThinLTO with a single code generation unit. The decode comparison is an isolated experiment. The dashboard still uses image elements for pointer coordinates, capture and accessibility.

### Agent response sizes

Run `just bench-agent` to compare full, compact and unchanged delta JSON on a synthetic accessibility list of 100 enabled rows with 20 visible centers. The benchmark verifies the element counts and reports stdout bytes including newlines. These are payload sizes. Actual token counts and the fraction of omitted nodes vary with the model and screen.

## Driver contract

Run `cargo test --release -p driver bench_driver -- --ignored --nocapture` to measure identifier lookup, normalized tap and verified wait on the in-memory driver. The JSON reports nanoseconds after 100 warm-ups over 1,000 samples. This measures shared Rust logic only. Compare it with the agent loop above for transport and device costs. Run `cargo test --release -p runtime bench_ax -- --ignored --nocapture` for 1,000-element compact and delta timings.
