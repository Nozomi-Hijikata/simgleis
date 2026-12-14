# simgleis guides

[Install or update](../README.md#install) · [First verified tap](walkthrough.md) · [Connect MCP](mcp.md) · [Troubleshooting](validation.md)

## Choose a starting point

| Goal | Start here | Success looks like |
| --- | --- | --- |
| Explore without Xcode | [Offline discovery](mcp.md#check-the-connection-offline) | Four replies, no allocated devices |
| Run your own app | [First lane](guides/start.md) | A compact list of controls from your app |
| Try the included app | [Buyer walkthrough](walkthrough.md) | A single tap changes the counter to one |
| Watch multiple screens | [Dashboard controls](lanes.md#dashboard-and-background-behavior) | Separate tiles update without opening Simulator.app |
| Hand off to an agent | [Codex](mcp.md#codex) · [Claude Code](mcp.md#claude-code) · [Cursor](mcp.md#cursor) | The agent resumes the prepared device |
| Repeat a test in parallel | [Batch plans](cli.md) · [Two-lane example](../examples/two-lanes.json) | A report and per-lane artifacts |
| Recover after interruption | [Session recovery](guides/recover.md) · [Batch cleanup](cli.md#commands) | The state is known before another input |

## Keep a session predictable

A **lane** identifies a persistent simulator. A **lease** tracks its current ownership and expiry. An **observation** captures accessibility state at a point in time. A **reference** targets one element in that observation and lease.

- [Identity and leases](lanes.md#identity-and-leases) explains how to split worktrees, name devices and renew a lease.
- [Agent control](agents.md) covers references, waits, visual diffs, errors and transition history.
- [MCP tools](mcp.md#tools) lists accepted inputs and the [response guide](mcp.md#handle-responses) explains how to verify effects.
- [Capacity and recovery](lanes.md#capacity-and-recovery) covers warm devices, memory limits and cleanup.

Run `simgleis guide` to find the built-in guides for your installed version.

## Develop and measure

Read [architecture](architecture.md) for ownership and persistence, [dashboard protocol](dashboard.md) for HTTP and WebSockets, [local development](development.md) for the test pyramid and [performance](performance.md) for benchmarks and profiling.
