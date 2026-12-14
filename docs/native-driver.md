# Native driver preview

Use this backend to test background input, accessibility (AX) and Live video without a Node process. The default remains `serve-sim`. Both backends use `xcrun simctl` for simulator lifecycle and PNG screenshots.

## Try it

Use an Apple Silicon Mac, macOS 14 or later, a recent full Xcode with Swift 6.2 or newer, and an installed iOS runtime. Start in the checkout. The isolated home below leaves an existing daemon and its lanes alone.

```sh
cargo build --release --locked
bash scripts/build-native.sh
export PATH="$PWD/build/native:$PWD/target/release:$PATH"
export SIMGLEIS_HOME="$(mktemp -d /tmp/sg-native.XXXXXXXX)"
export SIMGLEIS_DRIVER=native
simgleis up
simgleis inspect
simgleis dashboard
# After closing the dashboard
simgleis release
simgleis daemon stop
```

Use the same environment for CLI, MCP and dashboard clients. Release active lanes before switching drivers in a shared home. Run `SIMGLEIS_DRIVER=serve-sim simgleis daemon restart` and unset `SIMGLEIS_DRIVER` to switch back. A driver mismatch rejects the command. A daemon predating this feature may report a disconnect until restarted.

## Behavior and limits

- The preview targets upright portrait iPhones with a single display. Raw video and normalized AX coordinates coincide in this orientation. There is no rotation compensation. Use the default driver for rotated screens. The companion rejects other device families and Duo.
- Input uses normalized coordinates, a 40 ms default tap hold (`SIMGLEIS_TAP_MS` from 8 to 100), a 12-interval swipe and printable US ASCII keys. The helper initializes HID on first input. An acknowledgement means dispatch succeeded. Use a verified wait or observe the field to confirm the app responded.
- A failed handshake, missing companion or failed HID setup stops the operation. Native mode does not run Device Hub repair, restart SpringBoard or replay input via another backend. After an uncertain result, inspect the app before issuing another command.
- The Rust workspace crate `simgleis-native` owns bounded pipe I/O, timeouts and child lifetime. The daemon caches one control process per active lease. Direct CLI calls with `SIMGLEIS_DAEMON=0` pay startup per process. Avoid mixing direct calls with a daemon holding the same device. A batch worker owns its own session.
- A separate JPEG process runs while there are stream subscribers. AX waits can borrow an existing video stream and otherwise rely on lane events and polling. Slow viewers share the latest frame. No per-device HTTP or WebSocket listener is required by the native companion.
- The build script fetches [serve-sim Swift sources at a pinned revision](https://github.com/EvanBacon/serve-sim/tree/4c894dc41e338edc1278c45970b773154310d5eb/packages/serve-sim/Sources) under Apache-2.0. It removes the Node entry point and patches keyboard delivery to report failures. Keep the adjacent `serve-sim.LICENSE` with the executable. An absolute local Git checkout can be supplied via `SIMGLEIS_SERVE_SIM_SOURCE`. Cargo builds do not fetch Swift sources. The helper uses private Xcode frameworks and needs retesting after Xcode changes.

## Compare on one Mac

Install the checkout's JS dependencies with `bun install --frozen-lockfile` for the baseline and benchmark harness. Use the same runtime, portrait iPhone, tap delay, lane count and sample count. Run from the checkout after building the companion as above.

```sh
for driver in serve-sim native; do
  (
    set -e
    export SIMGLEIS_HOME="$(mktemp -d /tmp/sg-bench.XXXXXXXX)"
    export SIMGLEIS_DRIVER="$driver" SIMGLEIS_DAEMON=1 SIMGLEIS_TAP_MS=40
    trap 'target/release/simgleis daemon stop' EXIT
    bash scripts/demo.sh --bench-loop 50 --devices 2
  )
done
```

Compare the two printed `report.json` paths. Check verified tap counts first, then p50, p95 and p99 of warm MCP rounds. Repeat with one lane and reverse the order. Use `--bench` for CLI dispatch timings. These warm runs exclude initial device and helper startup. MCP resource counters cover the measured process only. Check child CPU and memory separately with Live off and on. Verify focus stays on the foreground Mac app, text reaches the intended field, swipes scroll correctly and release closes the stream.

For transport overhead alone, run `cargo test --release --locked -p simgleis-native bench_stdio -- --ignored --nocapture`. This uses a shell peer with immediate acknowledgements. It excludes Swift, gesture delays and Simulator execution.
