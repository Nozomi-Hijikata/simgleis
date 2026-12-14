# Resume without duplicate input

Stop sending input after a timeout, disconnect or ambiguous result. The last operation may have reached the app.

1. Check `status` and compare lane, worktree and agent with the intended session. Do not acquire another worker's lane.
2. Call `resume` for an active lease. Check the live observation before consulting the transition graph. A missing graph edge does not prove an action failed.
3. Check the expected result with `wait` or inspect the app manually. Compact observations omit disabled elements. If the result remains uncertain, report the uncertainty and ask the operator before repeating a side effect.

## Common errors

- `stale_reference` or `target_unavailable` — Observe again. Check uniqueness, visibility and the current screen.
- `lane_busy` — Wait for the current command to finish, then recheck the screen.
- `inactive_lease` — Verify identity. With approval to allocate or reacquire, use `up` and check the app again.
- `input_unconfirmed` or `timeout` — Read `mayHaveApplied` and `next`. Never blindly resend input.

For local diagnostics use `simgleis inspect` or `simgleis screenshot` in the original shell. Keep captures private. Closing MCP does not release the device.
