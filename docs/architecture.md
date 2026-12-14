# Architecture

**0.1.0** · [Overview](../README.md) · [CLI contract](cli.md) · [Validation](validation.md)

Build a single Rust CLI with Cargo. Use Tokio for asynchronous child processes, a bounded set of worker tasks and cooperative cancellation. The coordinator joins workers after cleanup. Keep the scheduler and plan parser independent of macOS so they can run against fake drivers on Linux. Use a local registry for persistent devices and shared capacity. Keep batch artifacts in independent run directories.

## Cargo workspace

The CLI package and installed binary are both named `simgleis`. All libraries are private workspace members. The CLI routes commands to batch, MCP, daemon and interactive handlers. The daemon owns the socket protocol shared by CLI and MCP. The runtime owns lane actors and never imports those front ends. The driver crate contains the device contract, AX processing and frame notifications. Runtime and batch use the same backend selection.

Run `cargo test --workspace --locked` for all members, `cargo test -p driver --locked` for the device contract or `cargo build -p simgleis --no-default-features --locked` for the CLI without the console. Install a checkout with `cargo install --path crates/cli --locked`.

## Source map

| Location | Responsibility |
| --- | --- |
| [main.rs](../crates/cli/src/main.rs) | Parse the command, choose a runtime and handle shutdown. |
| [daemon](../crates/daemon/src/lib.rs) and [actors.rs](../crates/runtime/src/actors.rs) | Start a registry-scoped runtime, handle local connections and schedule bounded per-lane work. |
| [mcp](../crates/mcp/src/lib.rs) | Validate JSON-RPC tools, correlate concurrent requests and map typed actions to results. |
| [batch](../crates/batch/) | Validate plans, schedule disposable workers and recover interrupted runs from journals. |
| [lanes](../crates/runtime/src/lanes/) | Own persistent devices and leases. The CLI schema and dispatch, lifecycle transitions, device operations, SQLx storage, metrics, snapshots and helper supervision each have their own module. |
| [native](../crates/native/) | Drive HID, accessibility and live capture in Rust on Apple Silicon. |
| [driver](../crates/driver/) and [serve-sim](../crates/serve-sim/) | Manage external processes, serve-sim helpers, accessibility targeting and input transport. |
| [protocol](../crates/protocol/src/lib.rs) | Define dashboard requests, input commands and catalog types shared with TypeScript. |
| [dashboard](../crates/dashboard/src/) | Serve the console, route API calls and relay video. |
| [capacity.rs](../crates/runtime/src/capacity.rs) | Share admission and memory limits across batch and persistent devices. |
| [store](../crates/store/) | Own SQLite connections, schema, registry migrations and atomic file writes. |
| [visual](../crates/visual/) | Decode and compare screenshots using regions, masks and budgets. |

## Interactive execution

CLI and MCP share typed Rust actions. MCP caches its worktree identity and schemas per process. Discovery works offline. On macOS the runtime checks the Unix peer UID and accepts one versioned, length-prefixed JSON request per connection (8 MiB limit). A startup lock coordinates clients and a lifetime lock protects socket replacement. Only connection setup retries. Linux simulator doubles use a loopback listener with two random proofs in the private registry.

One runtime owns a SQLx pool and per-lane FIFO workers. Workers retire when their callers finish. The dashboard joins the same FIFO as CLI and MCP commands for lane operations. A standalone wait reserves one turn per probe. Screenshot reads take a short turn to check the lane, then revalidate after capture. Video only needs a turn at startup. Independent processes coordinate through device locks. The daemon retains native driver sessions across client requests. The optional serve-sim backend keeps each helper's input channel in a supervisor task.

Overlapping device inventories share one lookup. Adjacent overlapping MCP observations of the same lane can share one response. Any intervening command on that lane breaks sharing. Completed reads expire immediately. A verified tap uses the matching accessibility tree for its response and graph. The graph reuses the response fingerprint for the destination and for both endpoints of an unchanged transition. A later input always resolves its target against a fresh observation.

## Persistent ownership

The [interactive commands](lanes.md) use SQLx with a local SQLite database in WAL mode and full synchronization. Each lane transition writes one row. Generated columns index the device, active lane name and lease directly from the serialized record. The catalog and operation history share the database. Benchmarks and batch recovery journals use independent files. A short registry lock covers slot admission and lookup. A second advisory lock stays with the device through its operation. Different devices can run concurrently. A process exit releases its locks. No long-lived broker is required.

```mermaid
stateDiagram-v2
    [*] --> Preparing
    Preparing --> Ready: up
    Preparing --> Idle: pool warm
    Ready --> Recycling: release --pool
    Recycling --> Idle: erase and boot
    Idle --> Preparing: claim
    Ready --> Deleting: release or prune
    Idle --> Deleting: drain
    Deleting --> [*]
```

A failed transition leaves a record for recovery. Expiration is evaluated from the lease deadline. The optional Axum dashboard uses the same locks, device identity checks and operations. It validates the current lease generation for every device request. Read-only captures check the lease before and after simctl I/O without taking the command lock. This lets an agent operate a device while a dashboard watches it. Each grid page limits captures to four concurrent requests, with at most one in flight per tile. Switching modes or losing a lease discards the corresponding images.

## Batch ownership and ordering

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

The scheduler admits synchronized lanes together first, then independent lanes in plan order up to the job limit. Each worker awaits one operation at a time. Workers share no current device, working filename, or input selection. Report writes may serialize for short periods. No shared lock spans a device operation.

Optional signals, waits and barriers create a dependency graph. Each barrier is one shared node. Lane order and signal-to-wait edges must form a DAG. Physical devices and remote access are out of scope. A shared backend, account, Metro server, or host port can still couple two apps. Supply distinct test data and endpoints through launch arguments where needed.

## Components

| Component | Responsibility |
| --- | --- |
| Plan loader | Decode and validate the complete plan, resolve paths and check tool capabilities before allocating devices. |
| Run coordinator | Allocate a unique run ID, acquire an exclusive run lock, schedule workers and aggregate results in plan order. |
| Device driver | Wrap `xcrun simctl` for create, boot, readiness, install, launch, capture, shutdown and deletion. |
| Input driver | Open a session for the lane's exact UDID, dispatch input and read accessibility snapshots. |
| Process runner | Pass argument arrays without a shell, drain both pipes concurrently, enforce deadlines and reap owned children. |
| Run store | Persist ownership records, step outcomes, artifacts and the final report using atomic file replacement. |

The integration tests replace executables on PATH, exercising the same argument construction, pipes, deadlines and process lifecycle as a local run.

## Device lifecycle

1. Write an allocation intent containing the run ID, lane name and a random device name. Create a simulator with the exact device type and runtime from the plan.
2. Parse the returned UDID and persist it before boot. Pass this immutable identifier to every subsequent device operation. Never use `booted`, a display name, or the first available device as a fallback.
3. Boot and wait for readiness. Install the app, launch its bundle ID with the lane's arguments, and prepare the input driver if needed. Boot readiness alone says nothing about app readiness.
4. Execute steps in order. Poll fresh accessibility snapshots for a matching identifier. Send each tap once. A successful input command acknowledges dispatch only. A subsequent assertion verifies the effect.
5. On success, failure or cancellation, stop owned helper processes, shut down and delete the recorded device, and record the cleanup outcome. Release the worker slot after cleanup. Keep screenshots and logs.

### Input routing

The [native driver](native-driver.md) opens the booted device by UDID. Its worker serializes control operations and keeps the device lock through late completions. An independent encoder shares the latest frame among readers. Each AX operation uses its own delegate token to route requests across concurrent devices.

### Optional serve-sim transport

Use the [serve-sim CLI](https://github.com/EvanBacon/serve-sim#readme). Each worker starts a foreground helper with `--no-preview --quiet` and a candidate port. Its single-device readiness JSON must contain the expected UDID and a valid port. The worker uses the reported port on loopback. For helpers with WebSocket support, Rust sends a fresh HTTP GET to `/helper/<UDID>/ax` and reuses the connection within the helper lifetime. The driver normalizes the native tree to the serve-sim CLI schema, retaining the original paths, up to 500 elements and an 8 MiB response limit. A stale connection can be replaced once for a read. Older helpers use `serve-sim ax` with `--url` and `-d`. Capture the actual endpoint, verify the target and pass the UDID explicitly on every input and query. Clear inherited remote endpoint overrides. Reject ambiguous discovery or a mismatched device. Never kill an unrelated helper or send global keyboard or mouse events.

A bounded in-process channel sends taps directly to the daemon's supervisor for the matching device and lease. Other processes use a private loopback port. Each loopback request carries a per-supervisor token from the registry, two normalized coordinates and a flag for raw video coordinates. Clients hold the lane lock through the reply. The supervisor checks the lease and reuses its HID WebSocket, matching both begin and end acknowledgements by ID. A batch worker owns its connection directly. An ambiguous result fails the command without replay. Helpers without a WebSocket endpoint retain the CLI tap path for still images.

The [first experiment](validation.md) must establish whether helper discovery, binding and concurrent routing work for the selected version. If only a shared helper works, put it under the coordinator, require explicit per-request routing and repeat the isolation tests. Keep helper topology private to the driver.

### Cancellation and recovery

On interruption, stop admitting work, mark queued lanes cancelled, cancel active operations and allow bounded cleanup independent of the cancelled task. Send active helpers SIGTERM with a two-second grace period. Terminate cancelled command groups immediately. Let an in-flight create return its ID before cancellation. Preserve the primary failure if cleanup also fails.

After a crash, `simgleis cleanup` acquires the same exclusive run lock and reconciles the journal with the device list. Only delete a device when both its recorded UDID and generated name match. Treat an already absent device as clean. Report ambiguous ownership for manual review, including a crash between creation and recording the UDID. Never delete by prefix or reuse a stored PID as proof of ownership.

## Resource policy

Batch runs request two slots by default. Reserve slots for the lifetime of each batch using locked files, and reclaim stale reservations during subsequent admission scans. Persistent devices, including idle reserves, share the same capacity budget. Measure memory pressure, boot time and end-to-end time before raising the default. By default devices use stock services. When the plan specifies a [simslim](https://github.com/MobAI-App/simslim#readme) profile, apply it in place with `--no-reboot` before installation. Verify the result and check any declared service requirements. The report records the profile path and service names.

## Packaging

Use `license = "MIT"` in the Cargo manifest. Resolve external tools at runtime and report missing capabilities before starting a run. Keep external helpers in separate processes. Do not copy proprietary code or assets.

Before distributing a release, review the locked Rust dependency graph and applicable Apple terms. If distribution expands to include third-party code or binaries, review the exact versions and ship the required license texts, attribution and applicable NOTICE material. Identify modifications to Apache-licensed files. See the [Apache redistribution terms](https://www.apache.org/licenses/LICENSE-2.0#redistribution) and the [MIT license](https://opensource.org/license/mit).

## Accessibility waits

The native driver only watches frames from an already running Live feed. After a missed AX check, [the optional serve-sim driver](../crates/serve-sim/src/video.rs) subscribes to the helper's local MJPEG stream when available. Within one daemon, waits and dashboard viewers for the same helper and lease share the upstream connection. Separate processes may open separate connections. The last reader leaving cancels the stream. No frames are written to disk.

The initial frame and subsequent byte changes advance a sequence number. Identical heartbeats keep the dashboard alive without triggering extra AX reads. A wait coalesces frame bursts for a minimum interval of 50 ms after a miss. Standalone waits and change verification retry after 120 ms at most, identifier waits after 250 ms, plus the time needed for each probe. A stream failure leaves the timer active for the rest of that wait. Only AX samples count toward the 400 ms stability window.

## Dashboard capture path

The [React console](../web/src/) uses a [catalog hook](../web/src/features/useCatalog.ts) to coalesce updates and Zustand for layout preferences. Vite builds the [embedded files](../crates/dashboard/src/dist/). Axum serves the UI and [versioned protocol](dashboard.md) on the same loopback origin. The server permits four concurrent captures across tabs. Each tab queues visible snapshots with four client slots and aborts obsolete work.

Overlapping reads share an in-flight device inventory query. Once callers finish the lookup, the weak reference retains no device list. Every capture checks the lane before and after I/O. Only then does the server compare a lease-specific frame fingerprint with the browser's previous value. A match returns HTTP 204 without a PNG body. The fingerprint is a bandwidth optimization and grants no access. Input, lifecycle operations and CLI screenshots always verify device identity independently.

Live uses a same-origin WebSocket per visible lane. The dashboard checks the host and origin, then reads the dashboard token and lease from the first message. It verifies device identity under the lane lock and releases that lock before streaming. Tabs on one dashboard server share a single upstream MJPEG response per lane and lease. A Tokio watch channel retains the latest frame. The final subscriber dropping its receiver stops the relay. Local writes notify subscribers by device key. A single SQLite data_version probe per active registry checks for independent writers every 250 ms. The dashboard refreshes both its catalog and video leases from one read on changes and expiry. A failed read invalidates feeds. Supervisors wake on relevant notifications and expiry and validate ownership before input. At most four feeds per server start concurrently. Inventory reads can share an in-flight lookup across dashboard requests. Each operation verifies its own device and lease. Each client requests its next JPEG after decoding the previous one. The relay keeps only the latest complete waiting frame and rejects frames over 12 MiB. A separate control socket carries input and acknowledgements.

### AX wait subscriptions

Overlapping waits within a registry share one in-flight immutable AX sample per lease. Each listener owns its deadline, condition and stability baseline. Input completion and changed video frames wake readers. A 120 ms fallback covers AX-only changes and external writers. A new probe never reuses a completed read. Lease checks run before sampling and before returning a match. Input resolution always reads independently.
