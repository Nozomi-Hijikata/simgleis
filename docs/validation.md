# Validation and troubleshooting

[Overview](../README.md) · [Architecture](architecture.md) · [Example plan](../examples/two-lanes.json)

For an agent session, start with [MCP troubleshooting](mcp.md#troubleshooting) or [recover without duplicate input](guides/recover.md).

## Local checks

Run [the portable suites](development.md#test-pyramid) with `just check-all`. Use `just e2e-native` on an Apple Silicon Mac after [setup](../README.md) to run a two-lane stress plan. The demo has not yet been qualified on macOS.

| Symptom | Next check |
| --- | --- |
| Cannot find simctl or the SDK | Check `xcode-select -p` and `xcrun --sdk iphonesimulator --show-sdk-path`. Select a complete Xcode installation. |
| No matching simulator | Inspect `xcrun simctl list runtimes` and `xcrun simctl list devicetypes`. Install an iOS runtime or override the IDs. |
| Driver startup failed | Check native arm64 execution, the selected Xcode, the device type and `simgleis daemon logs`. For optional serve-sim, check Node and `helper.log`. |
| First wait times out | Verify that the app launched and its accessibility identifier is present. Try the sequential baseline and another installed runtime. |
| Wait after a tap fails | An acknowledged tap may have had no effect. Compare headless operation with Simulator.app already open in the background. |
| Cleanup failed | Retry `simgleis cleanup` with the full run directory. Inspect the journal and `xcrun simctl list devices` manually if the recorded identity is incomplete. |

## Interactive smoke test

Run `bun run demo --interactive` with two free slots. Open the printed URL, capture the buyer screen, enable Tap mode and click Open cart. Confirm that only the buyer counter advanced. Switch to the seller and repeat with Open inventory. Compare the UI tree to each screen. From another terminal run `simgleis status` and check that both devices disappear after Ctrl-C. Repeat in two Git worktrees with `simgleis up` to check stable per-worktree routing. See [lease recovery](lanes.md) for interrupted sessions.

## Input isolation on a Mac

The [UIKit fixture](../fixture/LaneFixture.swift) displays the role and a counter. Its accessibility ID changes after each tap. The stress demo asserts every intermediate count. Keep another application in focus while testing and note any focus changes.

For the optional serve-sim driver, run the following experiment directly with the external tools. Record macOS, Xcode, runtime, device type, serve-sim version and helper mode.

1. Create two disposable devices of the same type. Leave an unrelated simulator running. Install the fixture on both test devices and launch distinct scenarios.
2. Start helpers as described in the [input driver design](architecture.md). Check that each target returns its own identifier. Keep a text editor in the foreground and record focus changes.
3. Tap only the buyer ten times. Require counters of 10 and 0. Tap only the seller five times. Require 10 and 5. Check both identifiers and screenshots after each phase.
4. Start two concurrent loops with 20 buyer taps and 30 seller taps. Record monotonic start and end times to prove overlap. Require final counts of 30 and 35, no editor input or focus change, and no change to the unrelated device.
5. Stop one helper during a query. Require a bounded failure for that lane and continued progress on the other. Verify that an ambiguous target fails without a fallback tap.
6. Repeat with Simulator.app open in the background and with no UI host attached. Record each configuration independently. Clean up only the test devices and owned helpers.

A zero exit code alone cannot establish that input reached the app. [Upstream issue #153](https://github.com/EvanBacon/serve-sim/issues/153) describes a headless case worth testing. If a configuration drops input, exclude it from the supported matrix until the fixture passes.

## Runner acceptance criteria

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

## Release qualification

Run the generated `build/demo.json` plan with one and two jobs on the same Mac. Compare screenshots, assertions, report paths and device inventories before and after. Repeat ten times per setting. Publish the tested versions, success count, median wall time and peak memory pressure. Require zero cross-lane input, focus changes and leaked devices across all successful test runs. Report failures separately.

Only then repeat the measurements with an explicit simslim profile on fresh devices. Record the profile, verify required services and compare the same app assertions. Keep slimming opt-in even if it improves capacity.

## Live video and input

Start `just demo 2` on Apple Silicon. Choose **Live** in Grid and open the buyer. Arm a tap with **T** and click **Open cart**. Repeat after the first acknowledgement. Check for exactly two increments, an unchanged seller counter and no focus change. Compare the first and subsequent **Dispatch** times. Record visible response separately since dispatch excludes browser paint. Repeat with a rotated device and an off-center target. Return to Grid, hide the tab and verify that video connections close. Resume the tab and verify that the screens reconnect. Repeat with eight devices if capacity allows.
