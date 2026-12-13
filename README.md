# simgleis

Run independent iOS Simulator workflows in parallel on one Mac. Each **lane** gets a fresh simulator, a sequence of steps, and its own screenshots. A failed lane leaves the others free to finish. *Gleis* is German for railway track.

**0.1.0 · Experimental.** The runner has automated tests with process doubles. The UIKit demo and native input still need a live Mac run. There is no hosted service or CI setup.

## Try two simulators

Use an Apple Silicon Mac with full Xcode selected, an installed iOS Simulator runtime (iOS 16+), Rust 1.90+ with Cargo, Python 3.9+, Bun 1.3+, and Node.js 22 or 24. Open Xcode once to finish installing components. Check that `xcrun simctl list runtimes` lists an available iOS runtime.

```sh
git clone https://github.com/Nozomi-Hijikata/simgleis.git
cd simgleis
bun install --frozen-lockfile
bun run demo
```

Bun installs the pinned serve-sim package and runs the project scripts. The serve-sim executable uses Node.js.

The [demo](scripts/demo.py) builds the release CLI and a [UIKit app](fixture/LaneFixture.swift), signs the app locally, and generates `build/demo.json` for an installed iPhone type and runtime. No Xcode project, signing team, or physical phone is needed.

The buyer opens a cart and the seller opens inventory. Each lane checks its scenario, taps the center button, waits for exactly one tap and verifies the resulting page. The run deletes the devices it created and keeps the results. Look for two lines with `passed  cleanup=passed` and a path to `report.json`.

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

The CLI supports `waitFor`, normalized `tap` and `screenshot`. One worker executes a lane in order. Independent workers run concurrently. Use separate accounts or backend fixtures when app data is shared outside the simulator.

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

- [CLI and JSON reference](docs/cli.md)
- [Architecture and recovery](docs/architecture.md)
- [Validation and troubleshooting](docs/validation.md)

## Dependencies and license

simgleis is [MIT licensed](LICENSE). It invokes separately installed tools and does not bundle them.

| Tool | Use | License |
| --- | --- | --- |
| Xcode and simctl | Device lifecycle, app installation, launch and screenshots | Apple terms |
| [serve-sim](https://github.com/EvanBacon/serve-sim) | Tap and accessibility steps on Apple Silicon | [Apache-2.0](https://github.com/EvanBacon/serve-sim/blob/main/LICENSE) |
| [simslim](https://github.com/MobAI-App/simslim) | Optional, only for plans with a slim profile | [MIT](https://github.com/MobAI-App/simslim/blob/main/LICENSE) |
