# Architecture

[Overview](../README.md) · [Persistent lanes](lanes.md) · [Batch plans](cli.md) · [Local development](development.md)

simgleis ships one Rust executable. For interactive work, the CLI and MCP server share a local **daemon** that keeps driver sessions warm. The dashboard runs inside that daemon. For repeatable tests, `simgleis run` starts its own workers and deletes their simulators after the run. Both paths use the same device driver and capacity limits.

## System map

The arrows show who initiates each operation. The browser connects to the dashboard over loopback. Only local simgleis processes speak the daemon's socket protocol.

```mermaid
flowchart TB
    CLI["simgleis CLI"]
    Agent["Agent"] -->|stdio JSON-RPC| MCP["simgleis mcp"]
    Browser["Browser · React"]
    subgraph Daemon["Local daemon"]
        RPC["Local request handler"]
        Web["Axum dashboard"]
        Lanes["Queues and leases"]
        Pool["Driver sessions by lease"]
        RPC -->|open or reuse| Web
        RPC --> Lanes
        Web --> Lanes
        Lanes --> Pool
    end
    CLI -->|local socket| RPC
    MCP -->|local socket| RPC
    Browser -->|HTTP and WebSockets| Web
    Lanes --> Registry[("SQLite and file locks")]
    CLI -->|run| Batch["Disposable batch workers"]
    Batch -->|reserve slots| Registry
    Batch --> Files["Run directory"]
    Pool --> Driver["Rust driver"]
    Batch --> Driver
    Lanes --> Simctl["xcrun simctl"]
    Batch --> Simctl
    Driver -->|input, accessibility, Live| Devices["iOS Simulators by UDID"]
    Simctl -->|lifecycle, apps, PNG| Devices
```

The [CLI entry point](../crates/cli/src/main.rs) chooses the execution path. The [MCP server](../crates/mcp/src/lib.rs) translates agent requests into the same typed actions as the [interactive CLI](../crates/cli/src/interactive.rs). Tool discovery and embedded guides work offline.

### What stays running?

| Lifetime | Owner and state |
| --- | --- |
| Client | The caller resolves the worktree and agent, selects a lane and resolves the app path. MCP correlates concurrent tool calls over stdio. |
| Daemon | A shared registry handle, lane queues, driver sessions and an optional dashboard listener. The daemon inherits the toolchain and Xcode selection at startup. |
| Persistent lane | SQLite stores ownership and the device binding. CoreSimulator holds the device and its app data. Both survive daemon shutdown. |
| Batch run | A coordinator owns its worker slots and output directory. The journal and report survive worker exit. |

## Interactive execution

The first supported request for a registry starts the [daemon](../crates/daemon/src/lib.rs) from the current executable. A startup lock coordinates competing clients. A lifetime lock protects socket replacement. On macOS the [transport](../crates/daemon/src/transport.rs) checks the peer UID on `registry-v1/runtime.sock`. Each connection carries one versioned, length-prefixed JSON request and reply, each limited to 8 MiB. Linux test doubles use authenticated loopback connections.

The daemon accepts up to 128 simultaneous connections. Losing the client signals cancellation. Only connection establishment can retry. If a connection breaks after a tap was sent, check the lane with `resume` or `inspect` before issuing another tap.

The daemon exits after five idle minutes when it has no clients, dashboard or pending maintenance deadlines. `daemon stop` closes the listener and dashboard, allows bounded time for active requests to finish and stops driver sessions. `release` deletes a persistent device. See [local runtime management](lanes.md#local-runtime).

### Direct execution

`SIMGLEIS_DAEMON=0` runs the lane runtime inside the calling process. The same SQLite records and advisory locks coordinate independent processes. Queues and native sessions stay local to each process. A second process can therefore find the driver busy on an already active device.

The daemon's [action list](../crates/daemon/src/lib.rs) determines which commands it accepts. Checkpoints, lease watches, file recordings, replay and explicit trace files run locally. A direct dashboard serves in the foreground. Batch commands always run in the caller.

### Following a verified tap

For `simgleis tap-id buyer.open --wait-for buyer.cart`, the lane runtime follows these steps.

1. **Order the command.** The [lane actor](../crates/runtime/src/actors.rs) grants one turn at a time in FIFO order. A full 32-entry mailbox rejects work. Other lanes continue independently.
2. **Check ownership.** Under the device lock, the runtime re-reads the lane record, checks the owner and lease, and verifies the booted UDID and generated device name against the Simulator inventory.
3. **Resolve and send.** [Input handling](../crates/runtime/src/lanes/operations.rs) resolves the target against a fresh accessibility (AX) snapshot and sends the tap once through the driver. The acknowledgement confirms dispatch.
4. **Check the effect.** The driver waits for `buyer.cart`. A timeout here can mean the tap reached the app. When a response includes an observation, the matching snapshot can also supply the [transition graph](../crates/runtime/src/lanes/semantic.rs).

A standalone `wait` takes a turn for each probe, allowing other commands to change the screen between probes. Overlapping [waiters](../crates/runtime/src/lanes/feed.rs) on the same lease can share a pending AX sample. Each keeps its own deadline, condition and stability baseline. Input completion, changed frames and a fallback timer wake readers. Only AX samples establish a match. The stability check requires an unchanged AX tree for 400 ms.

Adjacent overlapping MCP observations can also share a pending result. Completed reads never satisfy a new request.

## Persistent ownership

A **lane name** selects a logical workspace. Its default derives from the canonical worktree root and agent. A **lease ID** identifies the current assignment. The **device key** determines the generated Simulator name, and the **UDID** targets the actual device. Reassigning a device, resuming an expired assignment or changing sharing rotates the lease. A stale dashboard tab cannot control the new assignment.

```mermaid
stateDiagram-v2
    [*] --> Preparing: reserve slot
    Preparing --> Ready: up
    [*] --> Recycling: pool warm
    Ready --> Preparing: resume
    Ready --> Recycling: temporary return or release --pool
    Ready --> Suspended: lease expires
    Suspended --> Preparing: owner resumes
    Suspended --> Deleting: standard grace ends
    Recycling --> Idle: erase and boot
    Idle --> Preparing: claim matching device
    Ready --> Deleting: release or prune
    Idle --> Deleting: drain or idle timeout
    Deleting --> [*]: remove record
```

[Acquisition](../crates/runtime/src/lanes/lifecycle.rs) first looks for the owner's named lane, then an idle device matching the device type and runtime. A new allocation needs a free slot. The runtime saves its intent before creation and the UDID before boot. A failed transition leaves a recovery record. The [maintenance task](../crates/runtime/src/lanes/maintenance.rs) reads the current record under the device lock before acting on a deadline. A changed lease or a renewal invalidates stale work. It drains driver sessions and checks the recorded UDID and generated name before Simulator operations. Suspension is a flag on the ready record. The daemon records cleanup intent before erase or deletion so it can finish interrupted returns without treating a pending checkpoint as disposable. See [retention policies](lanes.md#retention-and-automatic-cleanup).

[Checkpoints](../crates/runtime/src/lanes/checkpoint.rs) are separate cold clones. Each consumes a slot and stays out of the warm pool. A fork gets its own UDID and private lease. See [capacity and recovery](lanes.md#capacity-and-recovery).

### Storage and concurrency

The default registry is `~/.simgleis/registry-v1`. Set `SIMGLEIS_HOME` to change the parent directory. Clients sharing it cooperate under the same OS account.

| Mechanism | Scope |
| --- | --- |
| [SQLite store](../crates/store/src/lib.rs) | SQLx opens `state.sqlite3` in WAL mode with full synchronization. The [schema](../crates/store/src/schema.sql) derives indexed fields from one serialized lane record. It also stores operation history. Transition edges are scoped to a device key and lease. |
| Registry lock | Protects short lookup, migration and admission decisions. Booting and operating a simulator happen outside it. |
| Device lock | Serializes operations across processes. A separate driver lock prevents competing sessions for a UDID. |
| [Capacity](../crates/runtime/src/capacity.rs) | A per-user lock serializes admission across registries. Snapshot locked reservations before listing devices, then count each device key once and use the larger of observed and reserved workers per batch run. Release the admission lock before boot. Inventory names inform capacity only. |

Local writes publish a device key. While subscribers are active, one monitor per store checks SQLite `data_version` every 250 ms for independent writers. The dashboard uses one catalog read to update both the browser inventory and video permissions on changes or expiry. A failed read invalidates feeds.

## Device driver

The [Rust driver](native-driver.md) runs in the daemon for interactive sessions and in the batch process for plans. Both use [simulator tooling](../crates/simulator/src/lib.rs) for process management, `simctl` and input preparation.

- **Input and accessibility.** The [session pool](../crates/runtime/src/lanes/native_pool.rs) reuses one [worker](../crates/native/src/lib.rs) per active lease. The worker serializes HID and AX calls. A call that outlives its caller keeps its turn until it finishes. Expiry, release, recycling or a lease change retires the session.
- **Observation.** Each [AX read](../crates/native/src/apple/ax.rs) uses a fresh translator token and requests each node’s attributes together. Hit testing supplements the tree with controls missing from the hierarchy. The [driver contract](../crates/driver/src/device.rs) lets a wait stop early when the requested identifier is present.
- **Live video.** A separate encoder publishes JPEGs from IOSurface updates. AX waits can follow an existing feed without starting video. See [native validation](validation.md) and [performance checks](performance.md).

## Dashboard capture path

`simgleis dashboard` asks the [daemon console](../crates/daemon/src/console.rs) to bind an IPv4 loopback listener. A matching owner, mode and compatible port reuse the URL. The CLI can exit while the server keeps running. `dashboard --stop` stops that listener independently of the daemon.

[Axum](../crates/dashboard/src/lib.rs) serves the embedded [React app](../web/src/) and three [protocol](dashboard.md) channels. Rust [wire types](../crates/protocol/src/lib.rs) generate the TypeScript bindings. The private URL contains a session token. Device requests also carry the current lease.

| Channel | Path through the runtime |
| --- | --- |
| [HTTP API](../crates/dashboard/src/api.rs) | Lists lanes, manages devices, inspects AX and returns PNGs. [Snapshot capture](../crates/runtime/src/lanes/screens.rs) checks the lane before and after `simctl` I/O, releasing the queue turn during capture. An unchanged fingerprint can return HTTP 204. |
| [Control socket](../crates/dashboard/src/control.rs) | Carries catalog invalidations, input and acknowledgements. Input joins the same lane FIFO as daemon commands. Sharing allows another dashboard owner to interact. Installation and release remain owner-only. |
| [Video socket](../crates/dashboard/src/live.rs) | One visible lane per socket. Startup validates the lease and device under lock, then releases the lock. Tabs share the latest JPEG per lane and lease. A viewer requests the next frame after decoding, so a slow tab skips frames. |

The server limits simultaneous PNG captures and Live starts to four each. View-only mode permits catalog and snapshot access. [Clip recording](../web/src/features/MediaTools.tsx) uses the browser's canvas and MediaRecorder. CLI tap recording writes replayable steps to a local file.

## Batch ownership and ordering

The [plan loader](../crates/batch/src/plan.rs) validates lane order, signals, waits and barriers as a dependency graph. The [runner](../crates/batch/src/runner.rs) checks the app, runtime, tools and optional simslim profile before allocating devices. The default job limit is two.

1. Reserve capacity and lock an exclusive run directory. Admit synchronized lanes together first, then independent lanes in plan order up to the job limit.
2. Each worker journals a generated device name and creates a fresh simulator. It records the UDID before boot, installs and launches the app, then executes steps in order. Separate simulators may still share backend accounts or host ports.
3. On success, failure or cancellation, shut down and delete the device before freeing the worker slot. Preserve the primary error and any cleanup error separately. The coordinator joins workers and assembles the report in plan order.

After a crash, `simgleis cleanup RUN_DIR` acquires the same run lock and compares the [journal](../crates/batch/src/journal.rs) with the current device inventory. Both UDID and generated name must match before deletion. An absent recorded device is already clean. Missing or ambiguous identity requires manual review.

## Packaging

Cargo builds the `simgleis` binary and private workspace libraries. The default build embeds the dashboard. Use `--no-default-features` for a CLI-only build. [Visual comparisons](../crates/visual/) can run on local files. The [test pyramid](development.md#test-pyramid) covers the portable core, process doubles, Chromium and native Simulator runs.

Before distribution, review locked dependencies and applicable Apple terms. Include the required licenses, attribution and notices for any third-party material. See [licenses](../README.md#license).
