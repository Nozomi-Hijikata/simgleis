# First lane

Run `simgleis guide` offline to list topics. For live control use an Apple Silicon Mac with full Xcode and an installed iOS Simulator runtime for a single-display iPhone in portrait. Run `xcrun simctl list runtimes` before allocating a device.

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

If Device Hub blocks input, launch can restart SpringBoard and close running apps when no app is tracked. Use `--no-repair-input` to skip. If a tracked app needs repair, save your work before allowing `--repair-input`.

Look for an element in `elements` that belongs to the expected screen. Stop if the app or lane is wrong. See `simgleis guide verify` for one verified action.

## Connect a client

Configure the client to start `simgleis mcp --agent buyer` over stdio in this same worktree. The client owns the process. To prepare a new device through MCP, call `up`, `install` with `app`, then `launch` with `bundle` and optional `args`. Use a trusted .app under the server working directory or Xcode DerivedData. Set `inputRepair` to `skip` to prevent restarts. Request `resume` and compare the observation with the app you launched. If you used an explicit `--lane`, supply it to both processes. To return a temporary lane when the client disconnects, call `up` with `{"retention":"ephemeral"}`. Other lanes remain allocated.

## Finish

Run `simgleis release` from the original shell to discard the data. For one-off CLI tests, use `up --ephemeral` and release when finished. Unattended temporary lanes are erased at expiry. Ordinary lanes shut down at expiry and are deleted 24 hours later. Use `up --persistent` to keep the disk indefinitely. To continue later, keep the lane and use `simgleis renew --watch` during idle periods. Stop the watcher with Ctrl-C.
