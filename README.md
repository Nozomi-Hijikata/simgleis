# simgleis

Run independent iOS Simulator workflows in parallel on one Mac.

Imagine testing both sides of a purchase. One simulator opens a buyer's cart while another opens a seller's inventory. Each workflow needs its own app state, input target, screenshots, and failure report. In simgleis, each of these workflows runs in a **lane**. *Gleis* is German for railway track.

> **Design stage.** This repository contains the proposed interface and implementation plan. There is no executable or release yet.

## A first run

The [example plan](examples/two-lanes.json) runs two independent checks against the same Simulator build. Each lane selects a different launch scenario, taps a button, checks the resulting screen, and saves a screenshot. The fixture app is specified in the [validation plan](docs/validation.md).

```sh
# Proposed interface, once the CLI and fixture exist
simgleis run examples/two-lanes.json --jobs 2 --output ./runs
```

A successful run would produce a report like this.

```text
LANE    RESULT   SCREENSHOT
buyer   passed   buyer/cart.png
seller  passed   seller/inventory.png

Report  runs/01JEXAMPLE/report.json
```

Set `--jobs 1` to run the same checks sequentially. A failed check in one lane leaves the other free to finish. Both lanes use disposable devices, so the developer's existing simulators stay untouched.

## Scope

- Target macOS with Xcode, an installed iOS runtime, and a prebuilt Simulator app.
- Use Xcode's `simctl` for device lifecycle, app launch, and screenshots.
- Evaluate [serve-sim](https://github.com/EvanBacon/serve-sim) for targeted touch input and accessibility queries without taking desktop focus.
- Evaluate [simslim](https://github.com/MobAI-App/simslim) separately for reducing memory use. Stock simulator behavior is the baseline.

The first milestone is a two-device isolation test. A tap must visibly change only its intended app, even while another macOS app has focus. See the [test procedure](docs/validation.md) for the evidence required.

## Design documents

| Document | Question |
| --- | --- |
| [Architecture](docs/architecture.md) | How does a lane own a device and recover after interruption? |
| [CLI and plan format](docs/cli.md) | What can a caller request and how does it detect failures? |
| [Validation and milestones](docs/validation.md) | What must work on a Mac before parallel input ships? |

## Dependencies

The proposed Rust CLI invokes separately installed tools. This repository does not bundle their source or binaries.

| External tool | Use | License |
| --- | --- | --- |
| Xcode with `simctl` | Required for local simulator management | Apple terms |
| serve-sim | Required for plans with taps or accessibility checks | [Apache-2.0](https://github.com/EvanBacon/serve-sim/blob/main/LICENSE) |
| simslim | Optional memory experiments | [MIT](https://github.com/MobAI-App/simslim/blob/main/LICENSE) |

## License

simgleis is licensed under the [MIT License](LICENSE). External tools retain their own licenses.
