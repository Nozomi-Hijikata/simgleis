# Rust simulator driver

On Apple Silicon, `cargo install` includes the driver. Use a full Xcode installation with an iOS runtime and a booted, single-display iPhone in upright portrait. The driver uses private Apple APIs. Validate each Xcode and runtime combination before relying on automated input.

## Upgrade

Stop the old daemon with `simgleis daemon stop` and close old dashboard clients before installing the new binary. Remove `SIMGLEIS_NATIVE_LIB` and unset `SIMGLEIS_DRIVER` in your shell and MCP configuration. The former `native-ffi` and `native-ipc` modes have been removed. The Swift companion, external library and build script are no longer needed.

```sh
cargo install --locked --path crates/cli
simgleis up
simgleis dashboard
```

Use the same backend for clients sharing a registry. A driver mismatch fails before dispatch. For compatibility testing, install Node.js 22 or 24 and `serve-sim@0.1.50` separately, release any active test lanes, set `SIMGLEIS_DRIVER=serve-sim` and restart the daemon. The portable tests explicitly select this transport with doubles. Outside Apple Silicon macOS, the compatibility backend remains the default.

## Control and capture

- The daemon reuses one Rust control worker per lease. CoreSimulator resolves the exact booted UDID. SimulatorKit sends normalized touches and US keyboard events to that device. Typing selects direct input with the JIS Eisu key and accepts printable ASCII. Keyboard layout, autocorrection and app behavior can affect the result.
- An input acknowledgement means dispatch succeeded. Check the resulting UI. If the reply is lost, inspect before retrying. The worker keeps its lock until the operation returns. There is no automatic replay or switch to another backend.
- Each accessibility read gets a fresh tree and a separate translator token. The walk is bounded to 500 elements and 80 levels below the root. During startup the driver waits for valid screen bounds within the caller’s deadline, backing off from 50 to 250 ms. A missing reply during the walk fails the observation.
- Some controls only appear through hit testing. The driver checks the top and bottom bands and samples staggered columns in the interior at 32-point grid spacing. Discoveries expand the search to the row and both neighbours. A visited bitmap limits the pass to 600 points. Small isolated controls between probes can be missed. To check all uncovered grid points, start the daemon with `SIMGLEIS_AX_MODE=exhaustive simgleis daemon restart`. Restart without the setting to restore adaptive sampling.
- Batch `waitFor` and tap assertions that discard the snapshot can return once the fresh normalized tree contains the ID. On a miss the same walk continues into grid discovery. Reads used for targeting, recording or returning observations always complete discovery. Exhaustive mode also disables this shortcut.
- Live uses a single encoder per active feed. The worker coalesces display notifications, selects the native-size IOSurface and skips encoding an unchanged surface ID and seed. Readers share the latest JPEG. The last reader leaving stops capture. AX waits can use an existing feed without starting video.
- Device creation, app lifecycle and still PNG capture use `xcrun simctl`. The dashboard and MCP clients share the usual [local runtime](lanes.md#local-runtime). With `SIMGLEIS_DAEMON=0` the driver lives only for the current command. Avoid mixing direct and daemon access to a busy device.

## Verification

Start with [the regression checks](performance.md#native-driver-regression-checks) for a self-contained benchmark.

Use a disposable test device for the read-only smoke test. The test measures ten warm snapshots and checks two Live subscribers. Keep other clients off the device while measuring.

```sh
SIMGLEIS_TEST_UDID=YOUR_TEST_UDID cargo test --locked -p native --test simulator -- --ignored --nocapture
SIMGLEIS_AX_MODE=exhaustive SIMGLEIS_TEST_UDID=YOUR_TEST_UDID cargo test --locked -p native --test simulator -- --ignored --nocapture
```

For end-to-end validation, `just e2e-native` checks both fixture counters. `BENCH_SAMPLES=10 just bench-agent-loop 2` measures concurrent MCP observations and verified taps. Both commands create disposable simulators.

## Acknowledgements

The Rust implementation adapts simulator integration techniques and discovery logic from [EvanBacon/serve-sim](https://github.com/EvanBacon/serve-sim/tree/4c894dc41e338edc1278c45970b773154310d5eb/packages/serve-sim/Sources) under the [Apache License 2.0](../crates/native/LICENSE-serve-sim). The upstream accessibility bridge credits Meta's MIT-licensed [idb](https://github.com/facebook/idb). The Rust implementation uses its own worker, delegate routing, grid scheduling and JPEG pipeline.
