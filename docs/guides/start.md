# First lane

Run `simgleis guide` offline to list topics. For live control use an Apple Silicon Mac with full Xcode, an installed iOS Simulator runtime, Node.js 22 or 24 and serve-sim 0.1.50 on PATH. Run `xcrun simctl list runtimes` and `serve-sim --version` before allocating a device.

## Start from your app worktree

Build the app for Simulator. Set APP_PATH to its .app directory and BUNDLE_ID to its bundle identifier. Use a distinct agent name for each worker.

```sh
export SIMGLEIS_AGENT=buyer
simgleis status
simgleis up
simgleis install "$APP_PATH"
simgleis launch "$BUNDLE_ID"
simgleis observe --compact
```

Look for an element in `elements` that belongs to the expected screen. Stop if the app or lane is wrong. See `simgleis guide verify` for one verified action.

## Connect a client

Configure the client to start `simgleis mcp --agent buyer` over stdio in this same worktree. The client owns the process. Request `resume` and compare the observation with the app you launched. If you used an explicit `--lane`, supply it to both processes. Closing the client leaves the lane allocated.

## Finish

Run `simgleis release` from the original shell only when you intend to delete the device and its data. To continue later, keep the lane and use `simgleis renew --watch` during idle periods. Stop the watcher with Ctrl-C.
