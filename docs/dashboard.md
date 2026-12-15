# Dashboard protocol v1

The [React console](../web/src/) and the CLI use the same Rust lane registry and simulator drivers. The dashboard prints `http://localhost:PORT/#TOKEN` and binds to IPv4 loopback. The numeric `127.0.0.1` address remains available on the same port. Use the same hostname throughout a session. The daemon reuses the private URL for the same owner and mode until the server stops. Open it with the fragment intact. The browser keeps the access token in session storage and clears the fragment. Do not publish the URL.

## Channels

| Path | Transport | Purpose |
| --- | --- | --- |
| `/api/v1` | HTTP POST | Initial inventory, PNG capture, inspection, lifecycle and operation history |
| `/ws/v1/control` | One WebSocket per tab | Input, acknowledgements, heartbeats and catalog invalidations |
| `/ws/v1/video/{lane}` | One WebSocket per visible live device | JPEG frames with client backpressure |
| `/licenses` | HTTP GET | Third-party frontend notices |

The legacy `/api` and `/live` routes remain available. Only send requests to the dashboard origin printed by the CLI. Socket upgrades require a matching Host and Origin. Authenticate within five seconds. The HTTP API requires `X-Simgleis` and JSON content. The [Rust definitions](../crates/protocol/src/lib.rs) generate [TypeScript bindings](../web/src/generated/protocol.ts).

## HTTP

The dashboard serves `/dashboard.js`, `/dashboard.css` and `/licenses` with gzip when the client advertises it. Other clients receive the original bytes. Each resource uses a content-based ETag and varies by `Accept-Encoding`. A matching `If-None-Match` returns `304` without a body.

Send `{"op":"list"}` to obtain capacity, device metadata, lease generations and `viewOnly`. Use the returned `name` and `lease` for device requests. Re-read the list when the lease changes. A stale generation must never be substituted into an outstanding command.

| Operation | Additional fields | Result |
| --- | --- | --- |
| `resources` | None | Dashboard process CPU percentage and RSS in KiB from host ps |
| `screen` | `name`, `lease` | PNG or HTTP 204 when the supplied `X-Simgleis-Frame` matches |
| `inspect` | `name`, `lease` | Accessibility snapshot |
| `stats`, `trace` | `name`, `lease` | Last 100 recorded operations for this lane name, including previous generations |
| `create` | `name` | Acquire a new lane with the dashboard owner's defaults. Reject duplicate names. |
| `install` | `name`, `lease`, `app` | Install a Simulator .app from the dashboard host. Use an absolute path. |
| `prune` | `name`, `lease` | Delete one expired, owned lane after rechecking its lease. Excludes checkpoints. |
| `release` | `name`, `lease` | Permanently delete the owned simulator and its data |
| `tap` | `name`, `lease`, `x`, `y`, optional `raw` | Compatibility path for a single tap |

A view-only server accepts only `list` and `screen` over HTTP. Sharing grants access to inspection, history and input. Install, release and prune always require ownership. The `prunable` field identifies expired lanes eligible for owner cleanup. View-only dashboards cannot delete devices. Group actions issue one request per selected lease and report partial failures individually.

## Control

Use the JSON-RPC 2.0 envelope with one request per text frame and increasing positive integer IDs after authentication. This protocol subset omits batches and client notifications. The first request uses ID zero.

```json
{"jsonrpc":"2.0","id":0,"method":"session.open","params":{"token":"TOKEN"}}
```

```json
{"jsonrpc":"2.0","id":1,"method":"input.tap","params":{"lane":"buyer","lease":"LEASE","x":0.5,"y":0.6,"raw":true}}
```

```json
{"jsonrpc":"2.0","id":1,"result":{"dispatchMs":52.4}}
```

Use normalized coordinates in [0, 1]. Set `raw` for native portrait coordinates on live frames. The Rust driver supports upright portrait input. `input.swipe` accepts `lane`, `lease`, `raw`, `from` and `to` with point pairs. `input.type` accepts `lane`, `lease` and `text` with 1–1024 printable ASCII characters. The Rust driver reuses the HID client for taps, swipes and typing. Text is sent as key events.

The server accepts up to 16 concurrent operations per tab and one in-flight operation per lane. Match replies by ID. A busy lane returns `-32002`. View-only input returns `-32001`. Device errors use `-32000`. An invalid ID or envelope returns `-32600`. The client reserves a separate heartbeat slot and sends `session.ping` every 15 seconds and reconnects with capped backoff. A disconnect or missed input acknowledgement leaves the outcome uncertain. Inspect the device before retrying. The client never automatically retries input. A user may confirm a new tap or swipe from an acknowledged entry in the current Detail session.

Local writes publish changes immediately. While subscribers are connected, one task per store checks SQLite `data_version` every 250 ms for changes from other processes. `lane.updated` invalidates the catalog for all tabs. Each tab refreshes on connection and periodically reconciles capacity. This catches changes made by independent CLI processes. Input and screenshots always check the live lease.

## Video

The first text message contains `token`, `name` and `lease`. The path and message must name the same lane. The server sends one JPEG binary message and waits for `next` after browser decode. Each lane and lease shares one upstream feed across subscribers. Slow viewers skip intermediate frames. The client retains unused subscriptions for up to 1.5 seconds during navigation and closes them on tab hide. The server forwards byte-identical JPEGs at most twice a second while the source keeps producing frames. Grid normally targets up to 12 frames per second per tile and about 96 total. Each confirmed tap cancels the pacing delay for that feed. It gets triple weight in the shared Grid budget for 500 ms, capped at 30 fps. Selecting every tile keeps the total frame budget unchanged. A stalled live feed blocks input after two seconds without a decoded frame. Detail requests the next frame immediately. Frame URLs are replaced directly on the image element. React handles status changes and FPS updates.

See [local development](development.md#dashboard-development) for HMR, generation and tests.
