<p align="center">
  <img src="web/public/favicon.svg" width="144" alt="">
</p>

<h1 align="center">simgleis</h1>

<p align="center">One iOS Simulator per coding agent.</p>

Give each Git worktree its own iOS Simulator. Run agents in parallel on one Mac and watch them side by side in a browser.

[Install](#install) · [Try two simulators](#try-two-simulators) · [Use your own app](#use-your-own-app) · [Connect an agent](#connect-an-agent) · [All guides](docs/README.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/dashboard-dark.png">
  <img alt="Four lanes in the dashboard showing a cart, an order confirmation, inventory and recent orders" src="docs/dashboard.png" width="100%">
</picture>

*The dashboard with four simulated shopping sessions. The bundled demo uses a small UIKit app with a tap counter.*

## Install

Use a Mac with full Xcode selected, an installed iOS Simulator runtime and Rust 1.90+. Open Xcode once to install its components. Live video, input and accessibility require Apple Silicon and an upright, single-display iPhone simulator. For snapshots only, use `simgleis dashboard --view-only`.

```sh
xcrun simctl list runtimes
cargo install --locked --git https://github.com/Nozomi-Hijikata/simgleis.git --branch main simgleis
export PATH="$HOME/.cargo/bin:$PATH"
simgleis up
simgleis dashboard
```

Open the full URL printed by the dashboard. Keep it private because it grants access to the dashboard. The CLI includes the [Rust driver](docs/native-driver.md), dashboard and MCP server. The local daemon starts on demand.

A **lane** pairs a simulator with its owner and a lease. Run `simgleis up` again from the same worktree and agent to resume the default lane. Run `simgleis release` only when you want to discard its data.

For a CLI and MCP installation without the dashboard, add `--no-default-features` to the Cargo command. From a checkout, `just install` installs local changes and `just update` installs the latest main.

## Try two simulators

The [demo](scripts/demo.sh) builds and signs a [UIKit fixture](fixture/LaneFixture.swift) for an installed iOS 16+ runtime. It needs Bash 3.2+ and jq 1.6+ (`brew install jq`).

```sh
git clone https://github.com/Nozomi-Hijikata/simgleis.git
cd simgleis
bash scripts/demo.sh --interactive
```

Open the printed URL, select the buyer, press **T** and click **Open cart**. The buyer counter should advance once while the seller stays unchanged. Press **Esc** to disarm and **Esc** again to return to Grid. Ctrl-C in the terminal releases the demo lanes.

```sh
# Snapshots only
bash scripts/demo.sh --view-only --devices 2

# Eight lanes with two setup jobs at a time, subject to available capacity
SIMGLEIS_MAX_LANES=8 bash scripts/demo.sh --interactive --devices 8 --jobs 2
```

## Use your own app

Build an iOS Simulator `.app` with your project's build tools. You can install the same build on several devices. Each simulator keeps its own app data. Use separate test accounts if the devices share a backend.

For a Flutter app, run these commands in the app worktree. For other projects, set `app` to your Simulator build and use the same `plutil` command to read its bundle ID.

```sh
flutter build ios --simulator --debug
app=build/ios/iphonesimulator/Runner.app
bundle=$(plutil -extract CFBundleIdentifier raw -o - "$app/Info.plist")
```

Use a fresh name for each test and pass it to every command. This keeps the test separate from your default lane.

```sh
lane="test-$(uuidgen | tr '[:upper:]' '[:lower:]')"
simgleis up --lane "$lane" --ephemeral
simgleis install --lane "$lane" "$app"
simgleis launch --lane "$lane" "$bundle"
simgleis observe --lane "$lane" --compact
simgleis screenshot --lane "$lane"
```

Inspect the screen or [verify a tap](docs/lanes.md#verify-a-tap). When finished, run `simgleis release --lane "$lane"` to erase the test device. For an example with the bundled app, follow the [first verified tap walkthrough](docs/walkthrough.md).

## Choose how long to keep a lane

New lanes default to a one-hour lease. Successful owner operations renew it. Watching the dashboard alone does not. Choose a policy when you create a lane.

| Command | At expiry | What happens to the data |
| --- | --- | --- |
| `simgleis up` | Shut down | Run `up` again within 24 hours of expiry to resume. After that the daemon deletes the device. |
| `simgleis up --ephemeral` | Erase and return to the pool, or delete if full | Explicit release also clears the data immediately. |
| `simgleis up --persistent` | Shut down | Keep the disk until explicitly removed. |

Use `simgleis renew --watch` to keep a lease alive. After resuming a stopped simulator, launch the app again. **Explicit release discards data even on persistent lanes.**

Each registry keeps up to two clean simulators for reuse. New pool entries expire after 30 minutes without a claim. A matching device type and runtime can reuse a pooled simulator even at the allocation limit. Background [cleanup](docs/lanes.md#retention-and-automatic-cleanup) pauses while the daemon is stopped.

### Check capacity

Run `simgleis status` to see the lanes in the current registry. Use the default `~/.simgleis` across worktrees unless you need separate registries. If `lanes` is empty but capacity is in use, check `SIMGLEIS_HOME` in each shell.

| Status field | Meaning |
| --- | --- |
| `capacity.managed` | Devices managed here, including the local pool |
| `capacity.hostManaged` | Managed devices and pending creations across registries for this macOS user |
| `capacity.free` | New allocations possible after accounting for managed devices, batch reservations and available memory |

The default limit is four. Set `SIMGLEIS_MAX_LANES` consistently across clients to change it. See [capacity and recovery](docs/lanes.md#capacity-and-recovery).

## Connect an agent

Agents can run the CLI or launch `simgleis mcp` over stdio. See the setup for [Codex](docs/mcp.md#codex), [Claude Code](docs/mcp.md#claude-code) or [Cursor](docs/mcp.md#cursor). One MCP connection can drive multiple lanes. For a temporary MCP lane, call `up` with `{"retention":"ephemeral"}` and a fresh lane name. A clean disconnect returns it automatically.

- **Separate worktrees** get distinct default lanes. Within one worktree, set a different `SIMGLEIS_AGENT` in each agent's shell.
- **Shared dashboard** access is opt-in. Run `simgleis up --share` as the lane owner to let other local dashboard owners inspect and control it. Use `--private` to revoke access. Only the owner can install or release.
- **Offline help** is available through `simgleis guide`. In this checkout, Codex and Claude Code can also use the [simgleis skill](.claude/skills/simgleis/SKILL.md) to run the demo and check its report.

### Dashboard

Run `simgleis dashboard` in the same registry as the agents. Grid shows the host and registry counts alongside each device's estimated disk usage. Open Detail or **Expired · Review** to check the cleanup schedule.

Live starts automatically. Press **T** in Detail to tap or swipe, **Esc** to disarm and **L** to switch to snapshots. In Grid, select multiple devices and use **Sync tap** to send the same normalized tap to each one. See the [dashboard guide](docs/lanes.md#dashboard-and-background-behavior) for shortcuts, recording and group actions.

## How it works

The CLI and MCP server share a local daemon per registry. It hosts the dashboard, records leases in SQLite and serializes operations on each lane. The [native Rust driver](docs/native-driver.md) reuses a session per active lease for video, accessibility and input.

```mermaid
flowchart LR
    CLI[CLI] --> D[Local daemon]
    MCP[MCP server] --> D
    Browser -->|Loopback| D
    D --> Registry[(SQLite)]
    D -->|Lifecycle and app installation| X[simctl]
    D -->|Live video and interaction| R[Rust driver]
    X --> S[iOS Simulators]
    R --> S
```

Check `simgleis daemon status` without starting the daemon. See [architecture](docs/architecture.md) and [troubleshooting](docs/validation.md) for details.

### Batch runs

From the checkout, run `bash scripts/demo.sh` for a repeatable two-lane test or add `--jobs 1` for a sequential baseline. Batch workers delete their disposable simulators and keep screenshots, logs and `report.json` in the printed run directory.

Adapt [two-lanes.json](examples/two-lanes.json) for your own app. Paths are relative to the plan file. See the [batch CLI](docs/cli.md) for validation, parallel execution and cleanup after interruption.

## Development

Install [development prerequisites](docs/development.md), including Bun 1.3+, then run these commands from a checkout.

```sh
brew install just jq lefthook betterleaks
just setup
just check
```

Use `just check-all` to include Chromium and the embedded asset check. Linux tests use simulator doubles. Verify UIKit input, performance and desktop focus on your Mac. See [benchmarks and profiling](docs/performance.md) and the [test pyramid](docs/development.md#test-pyramid).

## Acknowledgements

Thanks to Evan Bacon’s [serve-sim](https://github.com/EvanBacon/serve-sim) for the idea of using hit tests to find controls missing from the Simulator accessibility tree, and to Meta’s [idb](https://github.com/facebook/idb) for its work on Simulator accessibility.

## License

The embedded React console includes [third-party notices](crates/dashboard/src/dist/licenses.md) and the [Tailwind CSS license](crates/dashboard/src/tailwind.LICENSE). The running dashboard serves these at `/licenses`.

The original simgleis code is [MIT licensed](LICENSE). The repository contains dependency manifests and lockfiles. Users install the tools below separately. Their licenses still apply. Review the [Xcode and Apple SDKs Agreement](https://www.apple.com/legal/sla/docs/xcode.pdf) for your use of Apple software. The native driver loads private Apple frameworks. The view-only dashboard uses simctl directly.

| Tool | Use | License |
| --- | --- | --- |
| Xcode and simctl | Device lifecycle, app installation, launch and screenshots | Apple terms |
| [simslim](https://github.com/MobAI-App/simslim) | Optional, only for plans with a slim profile | [MIT](https://github.com/MobAI-App/simslim/blob/main/LICENSE) |
