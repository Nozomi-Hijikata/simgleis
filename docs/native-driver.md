# Native driver preview

Use this backend to test background input, accessibility (AX) and Live video without a Node process. The default remains `serve-sim`. All modes use `xcrun simctl` for simulator lifecycle and PNG screenshots.

| SIMGLEIS_DRIVER | Control and Live video |
| --- | --- |
| `serve-sim` (default) | Existing Node helper |
| `native` or `native-ffi` | Load the Swift library inside the driver host |
| `native-ipc` | Run the Swift companion over framed stdio for isolation |

## Try it

Use an Apple Silicon Mac, macOS 14 or later, a recent full Xcode with Swift 6.2 or newer, and an installed iOS runtime. Start in the checkout. The isolated home below leaves an existing daemon and its lanes alone.

```sh
cargo build --release --locked
bash scripts/build-native.sh
export SIMGLEIS_NATIVE_LIB="$PWD/build/native/libSimgleisNative.dylib"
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

Only load a trusted library from an absolute path. The daemon takes its library path from its own environment and pins the library and active Xcode for its lifetime. Restart it after rebuilding, changing the path or switching Xcode. The IPC mode only needs `simgleis-native` on PATH.

Use the same environment for CLI, MCP and dashboard clients. Release active lanes before switching drivers in a shared home. Run `SIMGLEIS_DRIVER=serve-sim simgleis daemon restart` and unset `SIMGLEIS_DRIVER` to switch back. A driver mismatch rejects the command. A daemon predating this feature may report a disconnect until restarted.

## Behavior and limits

- The preview targets upright portrait iPhones with a single display. Raw video and normalized AX coordinates coincide in this orientation. There is no rotation compensation. Use the default driver for rotated screens. The driver rejects other device families and Duo.
- Input uses normalized coordinates, a 40 ms default tap hold (`SIMGLEIS_TAP_MS` from 8 to 100), a 12-interval swipe and printable US ASCII keys. Swift initializes HID on first input. An acknowledgement means dispatch succeeded. Use a verified wait or observe the field to confirm the app responded.
- An ABI mismatch, missing library, failed handshake or failed HID setup stops the operation. Native mode does not run Device Hub repair, restart SpringBoard or replay input via another backend. After an uncertain result, inspect the app before issuing another command.
- The workspace crate `native` owns both transports. The daemon keeps one control session per active lease. Direct calls with `SIMGLEIS_DAEMON=0` pay startup per process. Avoid mixing direct calls with a daemon holding the same device. A batch worker owns its own session.
- FFI passes typed input and borrows AX JSON for synchronous parsing in Rust. The [v1 C header](../crates/native/include/simgleis.h) specifies ownership. A unique numeric token ties each callback to one request. On timeout the host rejects overlapping operations and retains the device lock until completion. If Swift hangs permanently, restart the host and inspect the app before retrying. A native crash can take down the host and its other lanes. Use IPC if process isolation matters.
- IPC uses bounded length-prefixed replies and retires a failed control pipe. Live video uses a separate child in IPC and a separate subscription in FFI. Viewers share the latest JPEG. FFI copies changed frames once and reuses the bytes for heartbeats. AX waits can borrow an existing video stream and otherwise rely on lane events and polling.
- The build script fetches [serve-sim Swift sources at a pinned revision](https://github.com/EvanBacon/serve-sim/tree/4c894dc41e338edc1278c45970b773154310d5eb/packages/serve-sim/Sources) under Apache-2.0. It removes the Node entry point and patches keyboard delivery to report failures. It caches Xcode selection and framework initialization so AX reads avoid repeatedly launching `xcode-select`. Keep the adjacent `serve-sim.LICENSE` with both artifacts. An absolute local Git checkout can be supplied via `SIMGLEIS_SERVE_SIM_SOURCE`. Cargo builds do not fetch Swift sources. The helper uses private Xcode frameworks and needs retesting after Xcode changes.

## Compare on one Mac

Install the checkout's JS dependencies with `bun install --frozen-lockfile` for the baseline and benchmark harness. Use the same runtime, portrait iPhone, tap delay, lane count and sample count. Run from the checkout after building the library and companion as above.

```sh
for driver in serve-sim native-ipc native; do
  (
    set -e
    export SIMGLEIS_HOME="$(mktemp -d /tmp/sg-bench.XXXXXXXX)"
    export SIMGLEIS_DRIVER="$driver" SIMGLEIS_DAEMON=1 SIMGLEIS_TAP_MS=40
    trap 'target/release/simgleis daemon stop' EXIT
    bash scripts/demo.sh --bench-loop 50 --devices 2
  )
done
```

Compare the printed `report.json` paths. Check verified tap counts first, then p50, p95 and p99 of warm MCP rounds. Repeat with one lane and reverse the order. Use `--bench` for CLI dispatch timings. These warm runs exclude initial device and helper startup. MCP resource counters cover the measured process only. Check child CPU and memory separately with Live off and on. Verify focus stays on the foreground Mac app, text reaches the intended field, swipes scroll correctly and release closes the stream.

## Portable checks

Run these from the checkout. The C tests need a C compiler. The Swift tests use Swift 6.2 with the same package manifest and driver entry points as the macOS build, substituting only the Simulator dependencies and device validation.

```sh
bash scripts/test-ffi.sh c
bash scripts/test-ffi.sh swift
bash scripts/test-ffi.sh bench
bash scripts/test-ffi.sh swift-bench
```

The first two check delayed and malformed callbacks, tap and swipe sequencing, keyboard dispatch, concurrent device IDs, video sharing and failure propagation. The release benchmarks discard 500 warmups and time 10,000 calls per mode. The C peer replies immediately and skips real gesture timing. The Swift AX fixture includes asynchronous dispatch, a small JSON payload and Rust parsing. Neither measures Simulator latency.

## Direct Rust experiment

The standalone [Rust example](../crates/native/examples/direct.rs) dynamically resolves two Indigo constructors and frees the messages without sending them. The comparison calls the same function pointers through a minimal synchronous Swift wrapper. Run it without the wrapper by appending `rust-only`. It is isolated from the shipping driver.

```sh
bash scripts/bench-direct.sh fixture rust-only
bash scripts/bench-direct.sh fixture
# Apple Silicon Mac with a trusted active Xcode
bash scripts/bench-direct.sh simulator-kit
```

The C fixture checks argument order, touch coordinates, key codes and direction. Each path runs 10 warmup batches and 100 measured batches of 1,000 allocations and frees, alternating order. Percentiles describe batch means. The Mac run loads the actual private framework and fails if required symbols are absent. Recheck the assumed arm64 signatures and allocation contract against the selected Xcode before use. Symbol lookup cannot verify types.

A full Rust backend would also need the Objective-C HID client, queue, completion blocks, disconnect recovery, AX translator delegation and display capture. The pinned implementation discovers classes and selectors dynamically. Generating bindings from C declarations covers only part of that work. Compare delivery and verified app response on Mac before moving operations out of the shared Swift implementation.
