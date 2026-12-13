# simgleis

Give each coding agent a persistent iOS Simulator on one Mac. Run commands from a Git worktree to resume its device, inspect the app and send taps. Use disposable lanes for repeatable multi-device tests. *Gleis* is German for railway track.

**0.2.0 · Experimental.** The CLI and local dashboard have been tested with simulator doubles. Native input, UIKit and desktop focus still need verification on a Mac.

## Try two simulators

Use an Apple Silicon Mac with full Xcode selected, an installed iOS Simulator runtime (iOS 16+), Rust 1.90+ with Cargo, Python 3.9+, Bun 1.3+, and Node.js 22 or 24. Open Xcode once to finish installing components. Check that `xcrun simctl list runtimes` lists an available iOS runtime.

```sh
git clone https://github.com/Nozomi-Hijikata/simgleis.git
cd simgleis
bun install --frozen-lockfile
bun run demo --interactive
```

Bun installs the pinned serve-sim package and runs the project scripts. The serve-sim executable uses Node.js.

The [demo](scripts/demo.py) builds the release CLI and a [UIKit app](fixture/LaneFixture.swift), signs the app locally, and generates `build/demo.json` for an installed iPhone type and runtime. No Xcode project, signing team, or physical phone is needed.

Open the local URL printed by the demo. **Grid** shows both screens together, refreshing every three seconds. Select a device to open **Detail**, enable **Tap mode** and click the center button. Check the counter and use **Inspect UI** to read the accessibility tree. Ctrl-C shuts down the server and releases the demo devices.

### Monitor without input tools

For a read-only two-device demo, run `python3 scripts/demo.py --view-only`. It builds and launches the fixture with Xcode and serves local simctl snapshots. This path skips Bun, Node.js, serve-sim and simslim. It cannot perform accessibility assertions or tap an app.

To monitor existing persistent lanes, run `simgleis dashboard --view-only`. The grid shows your own and explicitly shared ready devices. Choose a 1, 3 or 5 second interval, or pause and refresh manually. See [dashboard controls](docs/lanes.md#dashboard-and-background-behavior).

## Drive an agent lane

From the checkout, prepare the fixture and expose the CLI and its input helper to the current shell.

```sh
bun run demo --prepare-only
export PATH="$PWD/target/release:$PWD/node_modules/.bin:$PATH"
simgleis up
simgleis install build/LaneFixture.app
simgleis launch dev.simgleis.LaneFixture -- --scenario buyer
simgleis wait buyer.open
simgleis tap-id buyer.open
simgleis wait buyer.cart
simgleis screenshot
simgleis release
```

Run `simgleis up` from different Git worktrees to allocate independent devices. Set a distinct `SIMGLEIS_AGENT` in each shell if agents share a worktree. Use `simgleis status` to see leases and memory headroom. Start `simgleis dashboard` to inspect existing lanes. See [persistent lanes, sharing and capacity](docs/lanes.md).

## Run disposable tests

Run `bun run demo` for an automated two-lane check. The buyer opens a cart and the seller opens inventory. Each lane checks its scenario, taps the center button, waits for exactly one tap and verifies the resulting page. The run deletes the devices it created and keeps the results. Look for two lines with `passed  cleanup=passed` and a path to `report.json`.

| Output relative to the run directory | What to check |
| --- | --- |
| `buyer/cart.png` | Buyer, Taps: 1, Cart opened |
| `seller/inventory.png` | Seller, Taps: 1, Inventory opened |
| `report.json` | Distinct UDIDs, overlapping lane intervals and successful cleanup |
| `<lane>/helper.log` | Helper diagnostics if input fails |

### Repeat or diagnose

```sh
bun run demo --prepare-only  # build without allocating devices
bun run demo --jobs 1        # sequential baseline
bun run demo --stress        # verify every tap, 30 buyer and 35 seller
```

Use `--runtime ID` and `--device ID` to override automatic selection. After an interrupted run, use the exact directory printed at startup.

```sh
./target/release/simgleis cleanup runs/<run-id>
```

Replace `<run-id>` with the actual UUID. Cleanup checks both UDID and generated name, refuses active runs and leaves artifacts intact. See [troubleshooting](docs/validation.md) if a run fails.

## Use your own app

Start with [two-lanes.json](examples/two-lanes.json). Set the installed runtime and device identifiers, Simulator build path, bundle ID, arguments and accessibility identifiers for your app. Paths in the plan are relative to its file. The example uses illustrative runtime IDs. The generated demo plan uses your local ones.

```sh
bun run simgleis check examples/two-lanes.json
bun run demo --prepare-only
bun run simgleis run build/demo.json --jobs 2 --output runs
```

The `bun run simgleis` script invokes Cargo with the local tools on PATH. To run the compiled binary directly, add `$PWD/node_modules/.bin` to PATH first.

The batch plan supports `waitFor`, normalized `tap` and `screenshot`. One worker executes a lane in order. Independent workers run concurrently. Use separate accounts or backend fixtures when app data is shared outside the simulator.

## Agent skill

Open this checkout in Codex or Claude Code. Both use the same [simgleis skill](.claude/skills/simgleis/SKILL.md) through a repository-local directory link. No global installation is needed.

| Agent | Example request |
| --- | --- |
| Codex | `$simgleis Run the two-lane demo and check screenshots, overlap and cleanup.` |
| Claude Code | `/simgleis Diagnose the failed lane in this report and check whether cleanup is needed.` |

The bundled report checker runs offline. Pass the path printed by the runner. Use `--require-overlap` only when at least two lanes should overlap.

```sh
python3 .claude/skills/simgleis/scripts/report.py "$REPORT" --require-overlap
```

## Development

```sh
cargo test --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```

The tests run on Linux and macOS with Python 3. They replace external commands in temporary directories and never touch real devices.

- [Interactive CLI and dashboard](docs/lanes.md)
- [Batch CLI and JSON reference](docs/cli.md)
- [Architecture and recovery](docs/architecture.md)
- [Validation and troubleshooting](docs/validation.md)

## Dependencies and license

The original simgleis code is [MIT licensed](LICENSE). The repository contains dependency manifests and lockfiles. Users install the tools below separately. Their licenses still apply. Review the [Xcode and Apple SDKs Agreement](https://www.apple.com/legal/sla/docs/xcode.pdf) for your use of Apple software. The input helper in serve-sim 0.1.50 loads private Apple frameworks. The view-only dashboard uses simctl directly.

| Tool | Use | License |
| --- | --- | --- |
| Xcode and simctl | Device lifecycle, app installation, launch and screenshots | Apple terms |
| [serve-sim](https://github.com/EvanBacon/serve-sim) | Tap and accessibility steps on Apple Silicon | [Apache-2.0](https://github.com/EvanBacon/serve-sim/blob/main/LICENSE) |
| [simslim](https://github.com/MobAI-App/simslim) | Optional, only for plans with a slim profile | [MIT](https://github.com/MobAI-App/simslim/blob/main/LICENSE) |
