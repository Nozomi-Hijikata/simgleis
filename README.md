<p align="center">
  <img src="web/public/favicon.svg" width="144" alt="">
</p>

<h1 align="center">simgleis</h1>

<p align="center">One iOS Simulator per coding agent.</p>

Run several agents on the same Mac, give each Git worktree its own device, and watch them side by side in your browser.

For Live, use [Apple Silicon with full Xcode](#install). For snapshots only, run `simgleis dashboard --view-only`.

```sh
cargo install --locked --git https://github.com/Nozomi-Hijikata/simgleis.git --branch main simgleis
export PATH="$HOME/.cargo/bin:$PATH"
simgleis up
simgleis dashboard
```

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/dashboard-dark.png">
  <img alt="Four simgleis lanes showing a cart, order confirmation, inventory and recent orders" src="docs/dashboard.png" width="100%">
</picture>

*Four independent lanes in the dashboard. These sample shopping screens illustrate a buyer and seller workflow. The bundled demo uses a simpler UIKit fixture.*

A **lane** keeps a simulator, its owner and its lease together. Run `simgleis up` again in the same worktree to resume it. Open the URL printed by the dashboard to see the screen. Run `simgleis release` when you're done.

[Guides](docs/README.md) · [Architecture](docs/architecture.md) · [First verified tap](docs/walkthrough.md) · [Connect an agent](docs/mcp.md) · [Troubleshooting](docs/validation.md)

## Features

- Keep a device across CLI calls. Install, launch, inspect, tap and capture screenshots.
- Watch several lanes in Grid or follow one agent in Detail. Filter by lane, agent, device, runtime or UDID.
- [Control lanes from agents](docs/agents.md) through the CLI or the built-in MCP server.
- Tap an accessibility identifier or snapshot reference, wait for the result and observe under one lane lock.
- Reuse erased, prebooted simulators and limit new allocations based on available memory.
- Run disposable test plans in parallel and keep screenshots, logs and a JSON report.
- Monitor devices with Xcode alone using `--view-only`. The dashboard prints a private `http://localhost:PORT/#…` URL and binds only to loopback.

Choose [how long to keep a simulator](docs/lanes.md#retention-and-automatic-cleanup) before a run. For a one-off MCP session, call `up` with `{"retention":"ephemeral"}`. A clean disconnect returns the device automatically. The daemon handles abandoned sessions when their leases expire.

## Why?

Two agents working on checkout and inventory can both have a booted iPhone. A command targeting whichever device happens to be booted can send a tap to the wrong app. simgleis records the device ID and checks its generated name before acting. An agent in another worktree gets a separate lane by default.

## Install

The [Rust driver](docs/native-driver.md) ships inside the CLI. Live video, input and accessibility on Apple Silicon use Xcode directly. Use an upright, single-display iPhone simulator.

Use a Mac with full Xcode selected, an installed iOS Simulator runtime and Rust 1.90 or newer. Open Xcode once to install its components. Check `xcrun simctl list runtimes` before starting a lane.

The Cargo command above installs the CLI and embedded dashboard. For an agent that only uses the CLI, add `--no-default-features` to the install command. This excludes the dashboard server and web assets. Reinstall with the default features and `--force` to restore them.

### Update

```sh
cargo install --locked --force --git https://github.com/Nozomi-Hijikata/simgleis.git --branch main simgleis
simgleis --version
```

Stop older dashboards and agents before upgrading. If your installed version supports it, run `simgleis daemon stop` before replacing the executable. The first registry access migrates existing lane records to SQLite and archives their JSON files. Use the same version across clients. See [registry migration](docs/lanes.md#registry-migration). Check `which -a simgleis` if an older checkout takes precedence. To install a specific revision, replace `--branch main` with `--rev COMMIT_SHA`. From a checkout, use `just install` for local changes or `just update` for the latest main.

## Try two simulators

The [demo](scripts/demo.sh) builds and signs a [UIKit fixture](fixture/LaneFixture.swift) for an installed iOS 16+ runtime. It needs Bash 3.2+, jq 1.6+ (`brew install jq`) and Bun 1.3+ for the interactive workflow. You can also run `bash scripts/demo.sh --interactive` directly.

```sh
git clone https://github.com/Nozomi-Hijikata/simgleis.git
cd simgleis
bun install --frozen-lockfile
bun run demo --interactive
```

Open the printed URL. Select the buyer, press **T**, then click **Open cart**. Check that the buyer counter advances and the seller stays unchanged. Press **Esc** to disarm, then **Esc** again to return to Grid. Before staging, the demo checks available slots including matching warm devices. Ctrl-C releases the demo lanes.

```sh
# Eight devices, with two setup jobs at a time. Memory limits still apply.
SIMGLEIS_MAX_LANES=8 bun run demo --interactive --devices 8 --jobs 2

# Read-only demo using simctl
bash scripts/demo.sh --view-only --devices 2

# Repeatable two-lane test with automatic cleanup
bun run demo
```

## CLI

| Command | Purpose |
| --- | --- |
| `simgleis up` | Resume or acquire a lane. New lanes shut down at expiry and retain data for 24 hours |
| `simgleis up --ephemeral` | Erase and return a temporary device on release or expiry |
| `simgleis up --persistent` | Keep data through expiry until explicitly removed |
| `simgleis status` | Show all leases and capacity as JSON |
| `simgleis daemon status` | Check the [shared local runtime](docs/lanes.md#local-runtime) without starting it |
| `simgleis dashboard` | Print a private dashboard URL |
| `simgleis inspect [--id ID]` | Read the accessibility tree or return exact matches |
| `simgleis tap-id ID --wait-for RESULT` | Tap once and verify a visible identifier |
| `simgleis observe --compact` | Get enabled elements and fresh tap references |
| `simgleis resume` | Return the current lane, observation and transition graph |
| `simgleis guide` | List offline guides for setup, observation, verification and recovery |
| `simgleis mcp` | Serve [tools, guides and prompts](docs/mcp.md) over stdio |
| `simgleis wait --stable` | Wait for the accessibility tree to settle |
| `simgleis observe --since before.json` | List added and removed elements |
| `simgleis renew --watch` | Keep the current lease alive until stopped |
| `simgleis replay steps.jsonl` | [Replay recorded taps](docs/lanes.md#observe-and-replay-an-agent-session) |
| `simgleis screenshot -o proof.png` | Save a PNG without overwriting a file |
| `simgleis release --pool` | Erase and reuse the device if the pool has room |
| `simgleis release` | Release the current device and discard its data |

### Examples

Run the buyer flow from the checkout. The fixture build also generates `build/demo.json` for the installed runtime.

```sh
bun run demo --prepare-only
export PATH="$PWD/target/release:$PATH"
simgleis up
simgleis install build/LaneFixture.app
simgleis launch dev.simgleis.LaneFixture -- --scenario buyer
simgleis wait buyer.open
simgleis inspect --id buyer.open
simgleis tap-id buyer.open --wait-for buyer.cart
simgleis screenshot
simgleis release
```

For multiple agents in the same worktree, set a different `SIMGLEIS_AGENT` in each shell. Use `simgleis up --share` to let another local dashboard owner see and control a lane. Revoke access with `simgleis up --private`.

### Dashboard

Press **⌘K** or **Ctrl+K** to find a device or switch themes. Drag a grip to reorder lanes. Check multiple tiles to install an app or release owned devices. Release deletes device data. Use the inspector for swipes, ASCII input, per-lane stats and trace downloads.

Live starts automatically in Grid and Detail. Use **Live** beside the view switcher or press **L** to toggle video. Your choice follows you between views. Tap mode keeps the video running. The CLI and dashboard share one driver session for the lease.

With Live off, Grid shows the snapshot menu. Choose Manual or a 1, 3 or 5 second interval. Grid remembers your selection until reload. Press **/** to filter, **F** to focus or **R** to refresh. Pick a screen and use **←** and **→** to move through matching devices. Enable **Follow** for one-second snapshots while idle. See the [dashboard guide](docs/lanes.md#dashboard-and-background-behavior) for controls and sharing.

In Live Grid, arm **Grid tap** to click one device. To send the same normalized tap to several devices, select their checkboxes, press **Sync tap**, then click a selected screen. Check each result before trying again. In Detail, drag while armed to swipe. The inspector can save or copy a PNG, record a short clip and display accessibility bounds.

Press **T** in Detail to toggle Tap. Tap and Grid tap stay active after successful input. Press **Esc** to stop. When zoomed in, drag to pan with Tap off or hold **Shift** while dragging with Tap on. **Fit** restores the full screen.

### Performance

Use `just bench-native-grid` to check discovery work on any host. On Apple Silicon, run `just bench-native` for [AX parity, verified taps and Live timings](docs/performance.md#native-driver-regression-checks).

Run `just bench-agent-loop 3` to measure three agents' lanes over one MCP connection. On macOS this builds the UIKit fixture and verifies each tap on disposable Simulators.

Run `just bench-dashboard 8` for an isolated browser benchmark or `just bench-size` to compare release sizes. Run `simgleis stats` to see per-lane timings and failure counts. Export a timeline with `simgleis trace > trace.json`. From a checkout, run `just bench 2 20` for two parallel fixture lanes with 20 warm taps each. Compare runs with `just bench-compare OLD_REPORT NEW_REPORT`. Use `just profile bench 2 20` to sample the same workload with Samply on macOS or perf on Linux. Linux uses simulator doubles to measure the CLI and local transport. See [benchmarks and profiling](docs/performance.md).

### Batch runs

Adapt [two-lanes.json](examples/two-lanes.json) for your app. Use separate accounts or fixtures when devices share a backend. Paths in a plan are relative to the plan file.

```sh
bun run simgleis check examples/two-lanes.json
bun run simgleis run build/demo.json --jobs 2 --output runs
bun run demo --jobs 1  # sequential baseline
bun run demo --stress  # verify 30 buyer and 35 seller taps
```

Check the printed run directory for `report.json`, `buyer/cart.png` and `seller/inventory.png`. After an interruption, run `simgleis cleanup runs/<run-id>` with the recorded UUID. See the [batch CLI reference](docs/cli.md) and [troubleshooting guide](docs/validation.md).

## Connectors

### MCP server

Use [install and launch](docs/mcp.md#launch-from-mcp) to start a prebuilt Simulator app directly from your agent. Check [input repair](docs/lanes.md#input-repair) before launching on a device with unsaved work.

One MCP connection can drive several lanes concurrently. On macOS, interactive clients automatically share a local runtime over a private Unix socket. No service installation is needed.

The installed binary includes MCP even with `--no-default-features`. Start with [offline discovery](docs/mcp.md#check-the-connection-offline) or configure [Codex](docs/mcp.md#codex), [Claude Code](docs/mcp.md#claude-code) or [Cursor](docs/mcp.md#cursor). Let the client launch `simgleis mcp --agent buyer` from the app worktree. Use the same agent name when preparing the lane.

```sh
simgleis guide start
simgleis guide observe
simgleis guide verify
simgleis guide recover
```

### Agent skill

Open this checkout in Codex or Claude Code. Both use the same [simgleis skill](.claude/skills/simgleis/SKILL.md) through a repository-local directory link. No global installation is needed.

| Agent | Example request |
| --- | --- |
| Codex | `$simgleis Run the two-lane demo and check screenshots, overlap and cleanup.` |
| Claude Code | `/simgleis Diagnose the failed lane in this report and check whether cleanup is needed.` |

The bundled report checker runs offline. Pass the path printed by the runner. Use `--require-overlap` only when at least two lanes should overlap.

```sh
bash .claude/skills/simgleis/scripts/report.sh "$REPORT" --require-overlap
```

## How it works

The Rust CLI uses `xcrun simctl` for device lifecycle and PNG capture. A per-lane lock serializes input. The daemon opens a Rust driver session on demand for each active lease. Live forwards JPEG frames and drops outdated ones while the browser decodes. Snapshot mode skips unchanged PNGs. See the [architecture and recovery guide](docs/architecture.md).

**Experimental.** Linux tests use simulator doubles. Verify UIKit input, performance and desktop focus on your Mac and Xcode version.

## Development

```sh
brew install just jq lefthook betterleaks
just setup
just fmt
just check
```

Run `just unit`, `just integration` or `just e2e` to select a layer. Use `just check-all` to include Chromium. See [dashboard development](docs/development.md#dashboard-development) and the [test pyramid](docs/development.md#test-pyramid) for setup and focused reruns.

## Acknowledgements

Thanks to Evan Bacon’s [serve-sim](https://github.com/EvanBacon/serve-sim) for the idea of using hit tests to find controls missing from the Simulator accessibility tree, and to Meta’s [idb](https://github.com/facebook/idb) for its work on Simulator accessibility.

## License

The embedded React console includes [third-party notices](crates/dashboard/src/dist/licenses.md) and the [Tailwind CSS license](crates/dashboard/src/tailwind.LICENSE). The running dashboard serves these at `/licenses`.

The original simgleis code is [MIT licensed](LICENSE). The repository contains dependency manifests and lockfiles. Users install the tools below separately. Their licenses still apply. Review the [Xcode and Apple SDKs Agreement](https://www.apple.com/legal/sla/docs/xcode.pdf) for your use of Apple software. The native driver loads private Apple frameworks. The view-only dashboard uses simctl directly.

| Tool | Use | License |
| --- | --- | --- |
| Xcode and simctl | Device lifecycle, app installation, launch and screenshots | Apple terms |
| [simslim](https://github.com/MobAI-App/simslim) | Optional, only for plans with a slim profile | [MIT](https://github.com/MobAI-App/simslim/blob/main/LICENSE) |
