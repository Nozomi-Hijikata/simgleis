# Persistent lanes

[Overview](../README.md) · [Batch plans](cli.md) · [Architecture](architecture.md)

A persistent lane keeps a Simulator and its app state available between commands. Use the batch runner for disposable workflows. Both modes share admission limits.

## Local runtime

Run an ordinary command such as `simgleis up`. The first interactive request starts a background process from the installed executable. Other worktrees and agents with the same registry share that process. The caller resolves the worktree, lane, agent and app path. Use absolute PATH entries. The caller supplies the current resource limits. The runtime inherits its toolchain and Xcode selection at startup. Restart it after changing those settings or updating the executable.

```sh
simgleis daemon status
simgleis daemon start
simgleis daemon logs
simgleis daemon restart
simgleis daemon stop
```

Before upgrading to protocol 3, run `simgleis daemon stop` with the old executable in each active registry. Restart CLI and MCP clients together. The daemon treats existing lanes without a retention field as persistent.

Daemon status and logs work without starting the runtime. The runtime exits after five idle minutes when it has no clients, dashboard or pending maintenance deadlines. Stopping the runtime disconnects its dashboard and closes its driver sessions. SQLite retains leases and Simulator state remains on the host. Use `release` to remove a device. After a disconnect, inspect state with `resume` before repeating an input.

The macOS socket lives inside the private `registry-v1` directory under `SIMGLEIS_HOME` (default `~/.simgleis`). Use a short absolute path. Keep this directory owner-only. For troubleshooting, set `SIMGLEIS_DAEMON=0` in the CLI or MCP client environment. This runs the same operations directly with the same registry and file locks. Batch commands, file-based recordings and diagnostics, explicit trace files and lease watches also run directly.

## Install once, use from any worktree

From the simgleis checkout, run these commands in the shell that will launch your agent. Keep the absolute PATH entries when switching projects.

```sh
cargo build --locked --release
export PATH="$PWD/target/release:$PATH"
```

In the app's worktree, build a Simulator .app with the project's own build command. Then use the example below with real values for the app, bundle and accessibility IDs.

```sh
simgleis up
simgleis install "$APP_PATH"
simgleis launch "$BUNDLE_ID" -- --scenario buyer
simgleis inspect
simgleis wait buyer.open
simgleis tap-id buyer.open --wait-for buyer.cart
simgleis screenshot -o cart.png
simgleis terminate "$BUNDLE_ID"
simgleis release
```

The launch arguments in this example belong to the included fixture. Omit the separator and arguments for a normal launch. Use a new screenshot filename each time. An omitted output path generates a unique name.

## Identity and leases

- The default lane name is a stable hash of the canonical Git worktree root and the agent name. Outside Git the current directory is the root. Changing branches in place keeps the same lane.
- Set `SIMGLEIS_AGENT` once per agent process when sharing a worktree. The default is `default`. Two clients with the same root and agent share an identity. `--agent` overrides the environment.
- Use `--lane NAME` on every command for an explicitly named lane. Lane names are unique across the registry. Names and agent labels start with a lowercase letter and contain up to 48 lowercase ASCII letters, digits, hyphens or underscores.
- A lease coordinates cooperating clients under the same OS account. It provides no isolation against another process that can edit the registry or operate simctl directly. A per-device lock rejects simultaneous operations on the same device. Other devices remain usable.
- The default lease lasts 3,600 seconds. Set `up --ttl 7200` to change it. Successful owner operations, explicit `renew` and dashboard taps extend the lease. Dashboard captures, inspections and status polling leave it unchanged. Times in status are Unix seconds.
- Expired lanes lose control immediately. A stopped device still occupies a slot. The owner can resume them with `up`, release them, or use **Expired · Review** in the dashboard to delete owned expired lanes together. The dialog lists the devices before confirmation. It skips other owners and checkpoints. The server checks each lease again before deleting the device. Resume clears expired sharing permissions. Check `status` before pruning. Pruning applies to all expired owners in the registry and deletes their data.

```sh
# In the login agent's shell
export SIMGLEIS_AGENT=login
simgleis up --lane login-flow --ttl 7200
simgleis inspect --lane login-flow
simgleis renew --lane login-flow
simgleis release --lane login-flow --pool
```

## Retention and automatic cleanup

New CLI and dashboard lanes have a one-hour lease by default. Choose the policy at acquisition. Repeating `up` without a flag preserves the policy. Use a new lane name for a temporary test so that it cannot take over a durable assignment.

| New lane | When the lease expires | Data lifetime |
| --- | --- | --- |
| `simgleis up --ephemeral` | Erase and return the simulator to the pool, or delete it if full | Ends on release or expiry. MCP also returns a temporary lane when its session closes normally. |
| `simgleis up` | Shut down and keep the disk | Resume the same UDID within 24 hours of expiry. The daemon deletes it after that deadline. |
| `simgleis up --persistent` | Shut down and keep the disk | No automatic deletion. This also protects existing lanes created before retention policies were introduced. |

An ordinary CLI invocation ends after acquisition. Run `simgleis release` at the end of a temporary CLI workflow to return it immediately. If the process dies, expiry handles the abandoned lane. Reopening a stopped lane boots its disk and clears the tracked running app. Launch the app again. Explicit `release` or `prune` can still delete persistent data.

The daemon checks at startup, on registry changes and at intervals of at most 30 seconds while running. Allocation also checks for overdue devices. Stopping the daemon pauses background collection until the next start. Direct mode alone cannot schedule future work. Busy devices are skipped and checked again. A missing or mismatched identity never permits deletion of an unverified simulator. Checkpoints are excluded from automatic cleanup.

Each registry keeps up to two clean devices, including in-progress returns. New pool entries expire after 30 minutes without a claim. Only the same runtime and device type can reuse one. The pool never shares application data between owners. Old idle records without a return timestamp have no automatic deletion deadline.

In `status`, `retention` identifies the policy, `suspended` records a completed expiry shutdown, and `reclaimAt` is the earliest scheduled erase or deletion time in Unix seconds. It changes on renewal. A null value means no scheduled reclamation. `diskBytes` is the data directory size reported by Xcode, or null when unavailable. This is an estimate of usage, not a guarantee of physical space freed. Dashboard tiles show the size. Detail and **Expired · Review** show the cleanup schedule.

## Input repair

Before launch, simgleis checks the selected simulator for Device Hub interference. If the flag is set and the lane has no tracked app, the Rust driver clears the flag, restarts backboardd through simctl, waits for boot readiness and checks the flag again before launch. Batch lanes with input also check before launch. A missing or unreadable flag skips repair. A failed repair stops the launch. A later tap is never retried automatically.

**Repair restarts SpringBoard and closes running apps on that simulator.** Apps started outside simgleis may be untracked. Use `simgleis launch --no-repair-input BUNDLE_ID` to preserve them or to use Xcode alone. If the lane already has a tracked app, the default launch stops on a blocked flag. After saving any work, use `simgleis launch --repair-input BUNDLE_ID` with the original arguments to allow repair and relaunch.

## Commands

See [agent control](agents.md) for compact observations, reference taps, typing, swipes, waits, visual comparisons, session recovery and MCP configuration.

| Command | Behavior |
| --- | --- |
| `up` or `acquire` | Resume the same lease or claim a compatible clean device. Otherwise create one. Use `--device` and `--runtime` with exact identifiers to override the default iPhone on the newest available iOS runtime. |
| `status` or `list` | Print JSON for persistent devices, ownership, state, expiry and capacity. Batch slots appear as a count. |
| `tap X Y [--wait-for ID]` | Send one normalized tap. Top left is (0, 0), bottom right is (1, 1). |
| `inspect [--id ID]` | Print a fresh accessibility snapshot. With an ID, return only screen dimensions and the exact matches in elements. Missing IDs yield an empty array. Multiple matches stay visible. |
| `tap-id ID [--wait-for RESULT]` | Resolve one enabled element in a fresh snapshot and tap its center. Missing, ambiguous or off-screen centers fail. Use --wait-for to verify an expected identifier. |
| `wait ID` | Poll for an exact accessibility identifier for up to ten seconds. |
| `release` or `down` | Discard the selected device. Temporary devices and `--pool` requests return to the pool if space permits. |
| `pool warm 2` | Bring the number of matching ready reserves up to two. Accepts the same runtime and device flags as up. |
| `pool drain` | Delete idle reserves across the registry. |
| `prune` | Delete expired lanes, skipping busy devices. Add `--idle` to also delete all idle reserves. |

### Verify a tap

`simgleis tap 0.5 0.5 --wait-for buyer.cart` and `simgleis tap-id buyer.open --wait-for buyer.cart` hold one lane lock from dispatch through verification. The wait polls for an exact accessibility identifier for up to ten seconds. Pick an identifier that only appears after the transition. If the result is already present, an immediate match cannot prove the tap caused it. After any failure, inspect the current state before deciding whether to retry. The CLI never repeats a tap automatically.

### Observe and replay an agent session

Run these commands on a lane with the buyer fixture open.

```sh
simgleis wait --stable
simgleis observe > before.json
simgleis tap-id buyer.open --wait-for buyer.cart --record buyer.jsonl --on-error failure-1
simgleis observe --since before.json
```

- `wait --stable` requires 400 ms of matching accessibility snapshots. `wait --changed` compares subsequent snapshots with the first sample. Both default to a ten-second timeout (override with `--timeout-ms`), release the lane lock between probes and stop if the lease changes. Changes confined to pixels are invisible to these checks.
- With `tap` or `tap-id`, `--wait` captures a baseline before dispatch and waits up to ten seconds for an AX change while holding the lock. Prefer `--wait-for ID` when the expected result has a unique identifier. A clock or unrelated update could satisfy `--wait`.
- Save a complete `observe` response as the baseline. The delta lists added and removed elements, including duplicates. Edits appear as a removal and an addition. The screen field appears only when screen metadata changes.
- Run `simgleis renew --watch` in a separate process for long idle periods. It needs a TTL of at least two seconds and renews the original lease at one quarter of its TTL, capped at 30 seconds between renewals. Stop it with Ctrl-C. A replacement lease requires a new watcher.
- `--record FILE` appends successful CLI taps, their verification conditions and the identifiers added or removed between AX samples. Anonymous elements appear as null. Without a wait, the second sample may precede a transition. Each new file starts with mode 0600. Use a fresh file per session.
- Reset the target app to its starting state, then run `simgleis replay buyer.jsonl --lane test-copy`. Replay accepts 1–1000 trusted JSONL steps, validates the entire file before sending input and stops at the first error. The recorded changes are informational. Replay enforces each recorded wait. Inspect the target before retrying a failed or interrupted session.
- `--on-error NEW_DIR` requests a failure log and best-effort PNG for an owned device operation. The parent must exist. Existing directories are never reused. A busy, expired or inaccessible lane can prevent capture. Keep snapshots, recordings and failure directories private. These artifacts stay outside SQLite.

## Dashboard and background behavior

Run `simgleis dashboard` and open the printed loopback URL including its fragment. Keep this URL private. The command returns immediately and the daemon hosts one dashboard per registry. Run it again from the same worktree and agent to retrieve the same URL. Other owners can share lanes with that dashboard using `up --share`. They cannot retrieve its token. Use `--port 8484` at startup for a fixed port.

Run `simgleis dashboard --stop` as the original owner to stop only the dashboard. Stop it before changing the port or switching between interactive and view-only modes. A new server generates a new token. Direct mode (`SIMGLEIS_DAEMON=0`) runs an independent foreground server until Ctrl-C. The interactive demo uses direct mode for its server and releases its own temporary lanes on exit.

The [control channel](dashboard.md) notifies the browser when the device list changes. Active tabs also reconcile every 15 seconds and fall back to five-second polling when disconnected. **Grid** opens by default when at least two ready lanes are accessible. Grid uses the full window width and chooses the column count from the available width and height. Screens keep their aspect ratio. Narrow tiles move the agent name to the hover tooltip and keep the device and capture time below the screen. On smaller displays, scroll vertically to see additional rows. Only your own and explicitly shared ready devices appear. Interactive dashboards start in **Live**. Switch it off to show the snapshot menu. Grid then requests independent screenshots every three seconds initially. Choose an auto-refresh interval of 1, 3 or 5 seconds or select **Manual**. This setting applies only to Grid. **Refresh** requests another set of images even while paused. Hidden tabs suspend automatic captures.

| Control | Effect |
| --- | --- |
| `⌘K` or `Ctrl+K` | Open the command palette for device navigation, refresh and theme switching. |
| `/` | Filter Grid by lane name, agent, worktree, model, runtime or UDID. Press **Enter** to open the first match. |
| Auto layout | Pick a column count or let Grid choose. Narrow screens cap the count to keep devices legible. |
| `F` | Hide the header and metrics to give the screens more room. |
| `R` | Refresh visible devices or the selected Detail screen when input is disarmed. |
| `←` and `→` | Switch between matching devices in Detail. |
| Live / `L` | Toggle streaming beside Grid and Detail. The setting follows you between views until reload. Turning Live off restores the previous Grid snapshot interval. |
| Follow | Check Detail every second while idle. Pauses during input, while armed and in hidden tabs. Switching devices stops Follow. |
| `T` | Toggle Tap in Detail. Each click sends one tap. Clicks during dispatch are ignored. |
| `Esc` | Cancel an armed tap first, then return to Grid or exit Focus. |

Live uses the [Rust driver](native-driver.md) on Apple Silicon. Opening a live tile carries video into Detail. Tap **Live** again to return to snapshots. Offscreen tiles briefly retain their last frame and connection for fast navigation. Unused feeds close after 1.5 seconds. Hiding the tab closes subscriptions immediately. Refresh keeps healthy streams connected. Watching a stream does not renew the lease. Control sessions stay warm until lease retirement, so use snapshots if you want to minimize resource use. Grid normally requests up to 12 frames per second per tile. After a confirmed tap, Grid requests the next frame immediately and favors that tile for half a second, up to 30 fps within the shared budget. Live input requires a frame decoded within the last two seconds. Detail requests a new frame after each decode and displays the measured decode rate. Losing focus, switching devices or losing video disarms taps. Video retries three times with increasing delays, then keeps retrying about every 15 seconds with jitter. Input is never automatically replayed. If video stays offline, press **Refresh** in Grid or retry **Live** in Detail.

In snapshot mode, Grid loads a tile when it becomes visible. Filtered and offscreen tiles skip periodic work. Each visible refresh still captures a new PNG. When its bytes are identical, the browser keeps the decoded image and updates the capture time.

Select a card to open **Detail**. The selection itself sends no input. Use **Capture** for a fresh still or **Inspect UI** for accessibility data. **Tap** stays on after successful taps and swipes. Press **Esc** or click **Tap** again to stop. Live keeps video flowing during the tap. In snapshot mode the dashboard starts a capture immediately after dispatch. A second still around 450 ms after the first capture helps show completed animations. You can act on the first image immediately. Switching devices or starting another action discards any pending update. A still can become stale if the app moves. Check the result before issuing another tap.

After a tap, **Dispatch** measures the browser request through the input response, including driver startup when needed. In snapshot mode, **First capture** measures the next screenshot request through assignment of the image URL. These timings exclude the follow-up capture and browser paint. A fast response does not prove that the app changed. Verify the resulting screen or accessibility identifier.

Use `simgleis dashboard --view-only` to restrict this server to listing and screenshots. The server rejects live streams, taps and accessibility queries even if requested directly. The demo equivalent is `bash scripts/demo.sh --view-only`. Both skip the input and video driver. Other clients with the same owner can still issue CLI commands.

Other worktrees see metadata only by default. From each owner, use `simgleis up --share` to grant local dashboards capture, inspection, input and lane history access. Use `up --private` to revoke access. CLI ownership stays with the original agent. Changing sharing or reassigning a device rotates the lease ID so a stale page cannot tap its replacement.

simgleis sends input to the UDID through a lease-specific driver session and takes screenshots via simctl. It never drives the Mac pointer or keyboard. Desktop focus and headless support still need verification on the specific Xcode and runtime pair.

### Managing devices

**Grid tap** and **Sync tap** stay armed after successful clicks. An uncertain result disarms input. With a selection, only selected tiles accept that click. Keep all selected devices visible with live frames. **Sync tap** sends the same normalized coordinates concurrently to the selected leases (up to 16). The screens may differ. Verify the target names, check every result and inspect any uncertain outcomes before sending more input. Changing the selection, pressing Escape or losing focus cancels the armed action.

In Detail, arm **Tap** and drag more than six CSS pixels to swipe. **Zoom** enlarges the screen around the current center. With Tap off, drag the enlarged screen to pan. With Tap on, use **Shift + drag** to pan or drag the surrounding space. **Fit** restores 100%. **Save PNG** and **Copy** use the displayed frame at source resolution. **Record** captures live video locally for up to 60 seconds without audio on supported browsers. Stopping or leaving the view saves a clip. Clipboard access depends on browser permissions. **Inspect UI** can overlay a point-in-time set of bounds when the reported aspect ratio matches the image. Hide the overlay or inspect again after the app changes.

**Resources** samples the dashboard process, excluding simulator processes. **Last launch** shows the bundle last launched through simgleis in the current lease. External app switches are invisible to the CLI. **Replay** asks for confirmation before repeating one acknowledged tap or swipe in the same coordinate mode. Input history stays in memory and excludes typed content. Open the command menu with Cmd/Ctrl+K for shortcuts.

**New lane** acquires a device with the default runtime and device type. Drag the grip to reorder cards or click it to move a card to the front. When filtering, reordering affects only matching cards. Editing the filter clears the selection. Check several tiles for **Install** or **Release**. Enter a host path to a Simulator .app. Confirm the device names before releasing them. This deletes their data. Only the owner can install or release. If a batch partially fails, only failed devices remain selected. Check their state before retrying. The inspector offers vertical swipes, printable ASCII typing, a recent input list, statistics and trace export. The text field keeps unsent drafts until the device acknowledges input or you leave Detail. Layout preferences are local to the browser origin.

## Capacity and recovery

The registry lives under `~/.simgleis/registry-v1`. Set `SIMGLEIS_HOME` to an absolute base directory to isolate a registry. Registries have independent ownership and pools. They share admission under `~/.simgleis/admission-v1` for the same host user. `capacity.managed` counts entries in this registry. `capacity.hostManaged` also includes other generated simulator names and in-flight creations. `capacity.batch` counts reserved batch workers and any excess batch devices. Unrelated simulators do not consume managed slots. Keep the same `SIMGLEIS_MAX_LANES` setting across clients since each request supplies its own ceiling. Changing `SIMGLEIS_HOME` does not reset the count.

| Environment variable | Default | Meaning |
| --- | ---: | --- |
| `SIMGLEIS_MAX_LANES` | 4 | Maximum managed devices plus reserved batch slots |
| `SIMGLEIS_LANE_MB` | 1536 | Estimated MiB needed for one more simulator |
| `SIMGLEIS_RESERVE_MB` | 1024 | MiB of headroom left to the host |

At admission the runner estimates available memory from free, inactive and speculative pages on macOS. It uses the lower of remaining slots and the estimated number of additional devices that fit. Batch jobs can be reduced below `--jobs`. No available slot fails admission. This estimate cannot predict simultaneous allocations by other applications. Reaching the limit never forces deletion of retained data. Existing devices and matching idle reserves can be reused at the limit. Idle reserves count against capacity and are available only to persistent lanes.

If a process stops during setup, retry `up` with the same identity. For a failed recycle or deletion, retry `release`. Inspect `simgleis status` and `xcrun simctl list devices` before intervening manually. The runner checks the exact generated name and recorded UDID before lifecycle operations and refuses ambiguous ownership. The first live stream, tap, inspection or wait opens the driver session. Subsequent CLI and dashboard commands reuse it for that lease. Release, recycling, expiry and lease rotation retire it. The Rust worker reuses its HID client and takes a fresh accessibility snapshot for each query. A tap with an uncertain outcome is never retried automatically. Check the result with `inspect` or `wait`. Use `simgleis daemon logs` for runtime diagnostics. Use [batch cleanup](cli.md) for a disposable run directory.

## Registry migration

The first registry access creates `state.sqlite3` in `$SIMGLEIS_HOME/registry-v1` (default `~/.simgleis/registry-v1`). SQLx uses bundled SQLite. No separate database service or SQLx CLI is required. Use a local filesystem that supports file locking.

Stop older clients before upgrading and use one version across agents. The importer validates legacy files and commits the lane records in a single transaction before moving the original files to `legacy/`. A conflicting file blocks migration. Preserve the registry and reconcile the conflicting records before retrying. Do not start an older binary against a migrated directory. To back up the registry, stop the daemon and all clients and copy the complete directory, including any SQLite sidecar files.

See [performance](performance.md) for operation history, retention and the opt-out setting.

## Checkpoints and forks

**Creating a checkpoint shuts down the source simulator, closes its apps and boots it again.** Save work first. The source gets a new lease. Use test data only. The copy includes persistent simulator data and may include account state. In-memory state and remote services are outside the copy.

```sh
simgleis checkpoint create logged-in --lane original
simgleis checkpoint list
simgleis fork logged-in --lane checkout
simgleis fork logged-in --lane refund
simgleis checkpoint delete logged-in
```

Requires Xcode with `simctl clone`. Create from an active lane you own. Use the same worktree and agent for forks. Each fork needs a new lane name and boots privately with a fresh one-hour lease. Launch the app again on each device. Use independent backend fixtures when needed. Forks survive checkpoint deletion. Release them like ordinary lanes.

Each cold checkpoint reserves one capacity slot, expires after 24 hours and can be pruned after expiry. It cannot be operated or claimed with `up`. If a copy is interrupted, check `status`, use `up` on the source to resume it, and release any incomplete destination. If device identity cannot be verified, inspect the generated name and UDID before manual recovery.
