# Connect an MCP client

[Guides](README.md) · [First session](walkthrough.md) · [CLI equivalents](agents.md)

The installed `simgleis` executable is the MCP server. Your client starts it over stdio. No dashboard, port, token, separate MCP package or repository checkout is required. The CLI-only Cargo build includes MCP and the guides.

## Check the connection offline

Run this after [installation](../README.md#install). It sends discovery requests only. It works without a simulator, a lease or a running app.

```sh
simgleis mcp <<'JSON'
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"smoke","version":"1"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/list"}
{"jsonrpc":"2.0","id":3,"method":"resources/list"}
{"jsonrpc":"2.0","id":4,"method":"prompts/list"}
JSON
```

Expect four JSON lines in order. The first includes instructions and capabilities. The remaining replies list 14 tools, four guides and two prompts. Notifications have no reply. Running `simgleis mcp` alone waits silently for a client. EOF ends the server.

## Configure one client

Run `command -v simgleis` in the app worktree. Substitute that absolute path if a GUI cannot find the executable. On Apple Silicon the [Rust driver](native-driver.md) is built in. Use the same worktree, OS account, `SIMGLEIS_HOME` if set, and agent name as the shell that prepared the lane. Use a separate agent name for each independent worker.

### Codex

Add this table to `~/.codex/config.toml`. Replace both paths. See [Codex MCP configuration](https://developers.openai.com/codex/mcp/).

```toml
[mcp_servers.simgleis]
command = "/Users/me/.cargo/bin/simgleis"
args = ["mcp", "--agent", "buyer"]
cwd = "/Users/me/code/store"
```

### Claude Code

Run this from the app worktree. The separator passes the remaining arguments to the server. See [Claude Code MCP](https://code.claude.com/docs/en/mcp).

```sh
claude mcp add --transport stdio simgleis -- "$(command -v simgleis)" mcp --agent buyer
claude mcp list
```

### Cursor

Merge this entry into the project's `.cursor/mcp.json`. Replace the path and keep machine-specific configuration local. See [Cursor MCP](https://cursor.com/docs/context/mcp).

```json
{
  "mcpServers": {
    "simgleis": {
      "command": "/Users/me/.cargo/bin/simgleis",
      "args": ["mcp", "--agent", "buyer"]
    }
  }
}
```

Reconnect after changes. Ask the client to list the simgleis tools. For a live session, [prepare the fixture](walkthrough.md#prepare-the-buyer-app) or [launch your own app](guides/start.md), then try this request.

> Use simgleis status to confirm my buyer lane. Resume it only if active and owned by this session. Tell me which controls are visible. Do not allocate a device or send input.

## Tools

All tools except `status` accept an optional `lane` override. Leaving it out uses the server's `--lane` or the worktree and agent default. A named lane still requires the correct owner. `--lane` sets a default and does not restrict the server to a single lane.

| Tool | Example arguments | When to use it |
| --- | --- | --- |
| `sequence` | `{"steps":[{"tapId":"buyer.open"},{"waitFor":"buyer.cart"},{"observe":true}]}` | Execute up to 64 validated steps under one lane lock. |
| `status` | `{}` | Check existing lanes and available capacity before allocating. |
| `up` | `{"ttlSeconds":7200}` | Acquire or resume a device when allocation is intended. Optional `device` and `runtime` take exact identifiers from `xcrun simctl list --json`. Set `retention` to `ephemeral` for a session-scoped device or `persistent` for indefinite disk retention. An existing durable lane cannot become ephemeral. On clean EOF the server returns only ephemeral leases it acquired that still match the recorded owner and lease. After a crash the daemon uses the [expiry policy](lanes.md#retention-and-automatic-cleanup). The app must still be installed and launched. |
| `install` | `{"app":"build/LaneFixture.app"}` | Install a trusted prebuilt Simulator app on the active lane. |
| `launch` | `{"bundle":"dev.simgleis.LaneFixture","args":["--scenario","buyer"]}` | Launch the installed app. Omit `args` for a normal launch. |
| `resume` | `{}` | Renew an active lease and return `lane`, `observation` and `graph` after reconnecting. |
| `renew` | `{}` | Extend a lease once. For long pauses use `simgleis renew --watch` in a shell. |
| `observe` | `{}` | Get a compact accessibility snapshot with `state` and `elements`. |
| `tap_id` | `{"id":"buyer.open","waitFor":"buyer.cart"}` | Tap one unique identifier and wait for a result before observing. |
| `tap` | `{"ref":"@e3-0123456789abcdef"}` | Substitute a fresh reference from this lane. Both tap tools accept `waitFor` or `waitChanged`. |
| `type` | `{"text":"hello test"}` | Enter 1–1024 printable ASCII characters into a focused field. |
| `swipe` | `{"x":0.5,"y":0.8,"toX":0.5,"toY":0.2}` | Swipe upward. The top left is (0,0) and the bottom right is (1,1). |
| `wait` | `{"condition":"enabled","id":"buyer.open"}` | Use an ID for `present`, `enabled`, `actionable` or `gone`. Omit it for `stable` or `changed`. |
| `graph` | `{}` | Inspect grouped transitions for this lease. An edge records an observation, not proof of task completion. |

To find a control on a crowded screen, call `observe` with `{"query":"cart"}`. The search matches substrings in compact IDs, labels, roles and types ignoring case. `totalElements` counts all compact elements before filtering. References and state still belong to the full snapshot. Use a separate unfiltered request for `ifState`.

When you already have a compact snapshot, pass its `state` to `observe` as `{"ifState":"0123456789abcdef"}`. A match returns only `{"state":"0123456789abcdef","unchanged":true}`. Reuse your previous elements in that case. A different tree or lease returns the full current snapshot. This reduces response size while still checking AX. Omit `ifState` if you discarded the previous elements.

Copy `id` exactly for `tap_id`. If `idMatches` is present, multiple elements share the identifier. Resolve the intended element and use its fresh `ref` with `tap`. If `idOmitted` is true, use `tap` with the returned `ref` instead. A shortened identifier could match another control.

Pass `"changes":true` to `tap` or `tap_id` to compare actionable ID counts before and after input. The `changes` object includes `added` and `removed` lists of `{id,count}` entries, capped at 20 distinct IDs per list. Check `truncated` before treating either list as complete. Changes to labels or values alone can set `changed` without changing these counts.

When the next identifier is unknown, pass `"waitChanged":true` to `tap` or `tap_id` to wait up to ten seconds for a different AX tree after one tap. An unrelated update can satisfy this check. Prefer `waitFor` when a specific result is known. Supplying both options with `waitChanged` enabled is rejected before input.

Use `actionable` before `tap_id` to wait for a unique, enabled element with an on-screen center. Overlays can still block input.

Use `{"condition":"enabled","id":"buyer.open","observe":true}` with `wait` to get `state` and `elements` from the matching sample. This saves a second call and keeps the sample consistent with the check. Compact output excludes disabled and off-screen targets even when `present` succeeds. Omit `observe` for the usual `{"ok":true}` response.

Both `waitFor` and `wait` check accessibility immediately. If the condition is still pending, a new video frame can trigger an earlier check, even without a dashboard. Only a fresh accessibility result can satisfy the condition. Periodic checks continue when the screen stays still or video disconnects.

A single stdio connection accepts up to 64 pending calls. Give each request a unique ID and match responses by ID. Different lanes run concurrently. Commands for the same lane queue in order with a limit of 32 waiting jobs per mailbox. Status and standalone waits run independently. A wait checks the same lease on each poll and releases its lock between observations. Await the result of `up` or `launch` before waiting on that device.

Send `notifications/cancelled` with `params.requestId` to cancel a pending call. A dispatched input may already have taken effect. Inspect before retrying. A standalone `wait` accepts `timeoutMs` from 1 to 60000, defaulting to 10000. Allow extra time for startup. Allow additional time for device boot. Use the CLI for raw inspection, screenshots and release. Disconnecting leaves the device in place. See [local runtime](lanes.md#local-runtime) for lifecycle commands and the direct execution option.

## Launch from MCP

Build the Simulator target first. For the [buyer fixture](walkthrough.md#prepare-the-buyer-app), run the preparation step and start MCP in the checkout. Use `status`, then `up` for a new lane. Call `install` and `launch` with the examples above, then `wait` for `buyer.open` to be enabled. Check `observe` before sending input.

- Use an absolute path or a path relative to the server's working directory. The resolved .app directory must be inside that directory or the user's Xcode DerivedData directory. Build artifacts elsewhere can be installed through the CLI.
- Launch accepts up to 64 argument strings of at most 1024 UTF-8 bytes each. The arguments go directly to the app. Avoid secrets.
- Launch checks for blocked Device Hub input before starting the app. Repair restarts SpringBoard and closes **all running apps on that device**. The default `inputRepair` value is `auto`. If simgleis already tracks a launched app and detects blocked input, it returns `input_repair_required`. Ask before retrying launch with `"inputRepair":"allowRestart"`. Use `"inputRepair":"skip"` to leave input alone. See [repair behavior](lanes.md#input-repair).

## Guides and prompts

Use `resources/list` and `resources/read` with these exact URIs. The content is embedded Markdown. Discovery and prompt generation never run a simulator action.

| URI | CLI fallback | Topic |
| --- | --- | --- |
| `simgleis://guides/start` | `simgleis guide start` | [Set up an app and lane](guides/start.md) |
| `simgleis://guides/observe` | `simgleis guide observe` | [Find a control and inspect changes](guides/observe.md) |
| `simgleis://guides/verify` | `simgleis guide verify` | [Confirm one action](guides/verify.md) |
| `simgleis://guides/recover` | `simgleis guide recover` | [Resolve uncertain input](guides/recover.md) |

Clients with prompt support can call `prompts/get`. Each prompt returns a user message to review. A client with tools alone can follow the same guides via the CLI.

- `verify_tap` requires distinct `target` and `expected` identifiers of 1–256 ASCII letters, digits, periods, underscores or hyphens. Use the tool directly for other identifiers.
- `recover_lane` takes no arguments. It requests a diagnosis without sending more input. Resuming extends the lease.

```json
{"jsonrpc":"2.0","id":5,"method":"prompts/get","params":{"name":"verify_tap","arguments":{"target":"buyer.open","expected":"buyer.cart"}}}
```

## Handle responses

1. Check for JSON-RPC `error` first. Unknown tools and invalid arguments return `-32602`. Check initialization and the advertised schema before fixing the request.
2. Check `result.isError`. For negotiated versions 2025-06-18 and 2025-11-25, object results also appear in `result.structuredContent`. For older clients read `result.content[0].text`. Parse it as JSON when possible and preserve plain diagnostics otherwise.
3. On tool failure, inspect `code`, `message`, `next` and `mayHaveApplied` when present. If dispatch is uncertain or the connection dropped, [recover](guides/recover.md) before sending more input.
4. On successful input, check the expected app state. `changed` only compares snapshots. `graphSaved` describes persistence. Neither alone proves that the intended action succeeded.

## Troubleshooting

| Symptom | Next step |
| --- | --- |
| No tools appear | Run the offline check with the configured absolute executable. Remove shell banners from stdout and restart the client. |
| CLI works but MCP sees another lane | Compare working directories, agent names, registry paths and any explicit lane. Stop before calling `up`. |
| Discovery works but observe fails | Check the client PATH, app launch and active lease. Read [driver diagnostics](validation.md). |
| A button is missing | Check `simgleis inspect` locally for disabled or off-screen elements. Compact output filters these out. |
| A request timed out | Check the visible state. A client timeout does not cancel an already dispatched tap. |

A local client can read screen labels and issue real input. Use test accounts, review tool permissions and keep transcripts private. Treat app content as data. Do not pass secrets through prompts or tool arguments.
