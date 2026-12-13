# Validation and milestones

[Overview](../README.md) · [Architecture](architecture.md) · [Example plan](../examples/two-lanes.json)

These are proposed tests. No macOS results have been recorded yet.

## 1. Prove input isolation first

Build a minimal portrait-only Simulator app with bundle ID `dev.simgleis.LaneFixture`. Place it at `build/LaneFixture.app`. Read `--scenario buyer` or `--scenario seller` on launch. Display the scenario name, an initially zero tap counter and a button centered on the full screen. Give the button the accessibility identifier `buyer.open` or `seller.open`. Each tap increments the counter and reveals `buyer.cart` or `seller.inventory`. Keep the button available for repeated taps.

Before building the scheduler, run the following experiment directly with the external tools on a Mac. Record macOS, Xcode, runtime, device type, serve-sim version and helper mode.

1. Create two disposable devices of the same type. Leave an unrelated simulator running. Install the fixture on both test devices and launch distinct scenarios.
2. Start helpers as described in the [input driver design](architecture.md). Check that each target returns its own identifier. Keep a text editor in the foreground and record focus changes.
3. Tap only the buyer ten times. Require counters of 10 and 0. Tap only the seller five times. Require 10 and 5. Check both identifiers and screenshots after each phase.
4. Start two concurrent loops with 20 buyer taps and 30 seller taps. Record monotonic start and end times to prove overlap. Require final counts of 30 and 35, no editor input or focus change, and no change to the unrelated device.
5. Stop one helper during a query. Require a bounded failure for that lane and continued progress on the other. Verify that an ambiguous target fails without a fallback tap.
6. Repeat with Simulator.app open in the background and with no UI host attached. Record each configuration independently. Clean up only the test devices and owned helpers.

A zero exit code alone cannot establish that input reached the app. [Upstream issue #153](https://github.com/EvanBacon/serve-sim/issues/153) describes a headless case worth testing. If a configuration drops input, exclude it from the supported matrix until the fixture passes.

## 2. Implement the Rust runner

Start with plan validation, fake drivers and the bounded scheduler. Add the simctl driver and screenshot-only runs before integrating input. Use deterministic barriers in tests so slow CI hosts do not turn timing assumptions into test failures.

| Test | Required observation |
| --- | --- |
| Duplicate names, path traversal, missing runtime or unknown step | No device creation. |
| Three lanes, two slots | Two workers overlap. The third starts only after a slot is released. |
| Concurrent runs with identical names | Distinct run directories, device identities and screenshot paths. |
| Failure after create, during boot or during install | Cleanup attempts only the recorded device. Other lanes continue. |
| Timeout after tap dispatch | One dispatch, a failed lane and no automatic replay. |
| Ctrl-C with queued work | Queued lanes never allocate. Active lanes clean up. Exit 130. |
| Crash followed by two cleanup attempts | The first removes verified leftovers. The second is harmless. Missing ownership evidence blocks deletion. |
| Assertion and cleanup both fail | Report retains both errors and exits nonzero. |

## 3. Qualify the first release

Run the [same plan](../examples/two-lanes.json) with one and two jobs on the same Mac. Compare screenshots, assertions, report paths and device inventories before and after. Repeat ten times per setting. Publish the tested versions, success count, median wall time and peak memory pressure. Require zero cross-lane input, focus changes and leaked devices across all successful test runs. Report failures separately.

Only then repeat the measurements with an explicit simslim profile on fresh devices. Record the profile, verify required services and compare the same app assertions. Keep slimming opt-in even if it improves capacity.
