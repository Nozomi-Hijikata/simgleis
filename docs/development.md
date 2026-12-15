# Local development

Install Rust 1.90+ through rustup, Git, Bash 3.2+, curl, jq 1.6+, Bun 1.3+ and the following tools. Run these commands from a clone of the repository.

```sh
brew install just jq lefthook betterleaks
just setup
just --list
```

The root `bunfig.toml` sets a seven-day minimum release age (604800 seconds) for new dependency resolutions. Keep using `bun install --frozen-lockfile` to reproduce the checked-in graph.

Bun executes the TypeScript tests and benchmarks directly. The [Rust driver](native-driver.md) builds with Cargo on Apple Silicon. Setup adds rustfmt and Clippy to the active Rust toolchain, installs locked Bun dependencies and registers hooks in this checkout. Linux contributors can install the same tools from their upstream releases. No Xcode installation is needed to run the local checks.

| Recipe | Behavior |
| --- | --- |
| `just fmt` | Rewrite Rust and dashboard sources using rustfmt, Biome and Prettier. |
| `just fmt-check` | Report formatting differences without writing files. |
| `just lint` | Run Cargo check and Clippy on all targets with the lockfile. |
| `just typecheck` | Run TypeScript in strict mode without emitting JavaScript. |
| `just bench-size` | Build CLI-only and default release binaries and compare byte counts. |
| `just web-size` | Measure raw and gzip bytes for the checked-in dashboard and verify the 96 KiB compressed JS + CSS budget. |
| `just test` | Run unit and integration suites. |
| `just secrets` | Scan tracked and non-ignored untracked working files with Betterleaks. Skip symlinks and deleted files. |
| `just staged` | Scan staged changes with Betterleaks. Output is redacted. |
| `just check` | Run formatting, lint, type checks, working-file scanning and the browser-free tests. |
| `just check-all` | Check bundled assets and run both Chromium modes after `just check`. |
| `just bench 2 20` | Measure first and warm taps on Simulator lanes (macOS) or process doubles (Linux). |
| `just bench-compare OLD NEW` | Compare two report files. |
| `just stats` / `just trace` | Summarize local operations or export their timeline. |
| `just profile dashboard` | Record an optimized build with Samply on macOS or perf on Linux. See [performance](performance.md). |
| `just demo 4` | Start four demo devices on a Mac. Set `SIMGLEIS_MAX_LANES=8` for eight devices if memory permits. |
| `just dashboard --view-only` | View existing devices using the checkout binary. |
| `just install` | Install the current working tree with Cargo. |
| `just update` | Install the latest GitHub main with Cargo. This leaves your checkout unchanged. |

## Dashboard development

The [web workspace](../web/) uses React 19, Vite, TypeScript, Tailwind CSS, a shadcn-style Base UI button, Lucide and Zustand. Keep simulator state on the server. Persist layout preferences only. See the [dashboard protocol](dashboard.md).

1. Run `just web-server` in one terminal. Keep the URL private.
2. Run `just web-dev` in another. Use the printed `http://localhost:5174/` URL with the port changed to `5173`. Retain the fragment. Vite proxies HTTP and both socket routes to the Rust server.
3. Run `just web-test` for Vitest and Testing Library. Use `just bindings` after changing Rust wire types.
4. Run `just web-build` before committing UI changes. Commit the generated types and embedded files with their sources. Cargo consumers need no frontend build tools.
5. Run `just web-check` to compare a clean Vite build with the checked-in assets. `just check-all` also covers the browser flows. Use the pinned Bun version for reproducible builds.

Cargo compresses the generated JavaScript, CSS and third-party notices in `build.rs`. Run `just web-build` before measuring local frontend changes with `just web-size`. The size test verifies that decompression reproduces the original files. The budget applies to scripts and styles on first load. Notices load only when requested.

## Hooks

Follow the [repository commit rules](../AGENTS.md#commits). After pulling changes to the hook configuration, run `lefthook install`. The commit-msg hook reads the first line of Git's message file. Check a draft with `bash scripts/commit_msg.sh /path/to/message`. Run `just test` to exercise accepted and rejected subjects.

Pre-commit checks the staged diff for secrets and runs the whole-project formatting check when Rust or dashboard files are staged. Formatting checks read working files. Review partially staged changes with `git diff --cached`. Pre-push runs lint, TypeScript checks and the browser-free tests. These are local hooks. Use `lefthook run pre-commit` and `lefthook run pre-push --all-files` to exercise them directly.

Betterleaks 1.x uses the staged Git scanner. Versions with `stdin --git-diff` use a zero-context Git patch. Neither recipe scans history. To update a checkout, run `git pull --ff-only` followed by `just setup`.

## Test pyramid

Choose the lowest layer that can reproduce a failure.

| Layer | Command | Scope |
| --- | --- | --- |
| Unit | `just unit` | Vitest and Testing Library in `web/src` plus Rust tests beside the implementation in [crates](../crates/). Cover plan validation, device identity, lease access, coordinate transforms, accessibility targets and frame parsing. No simulator, sockets or subprocess fixtures. |
| Integration | `just integration` | [Process contracts](../tests/integration.rs) run the compiled CLI against isolated registries, real SQLite and simulator doubles. [Additional checks](../tests/integration/) cover WebSocket behavior, benchmark reports, commit rules and profiler selection. |
| Browser E2E | `just e2e` | [Playwright](../tests/e2e/) drives Chromium against the embedded dashboard. Eight synthetic lanes cover narrow and wide layouts, filtering, navigation, live reconnects, taps and handoff to the CLI. |
| Native E2E | `just e2e-native` | Run the [UIKit fixture](../fixture/LaneFixture.swift) on iOS Simulators with Xcode on Apple Silicon. This separate stress run creates disposable devices. See [native validation](validation.md). |

Install Chromium once with `bun run --bun playwright install chromium` or point `CHROMIUM` at a browser executable. The older `just browser` command is an alias for `just e2e`. Native E2E is separate from `just check-all`.

### Check guides and MCP

Run `just docs-check` to check local Markdown links, client configuration syntax, the documented stdio handshake, tool examples and embedded guide contents. Run `cargo test --locked --test integration mcp_` for discovery errors, legacy responses and a simulated buyer session. Neither check needs Xcode.

### Focused reruns

```sh
cargo test --locked -p batch plan
cargo test --locked --test integration registry::migrate_registry
cargo test --locked --test integration input::
cargo build --locked --features simgleis/test-driver
bash tests/integration/transport.sh target/debug/simgleis
bash tests/integration/benchmark.sh target/debug/simgleis
```

Each process case gets a temporary working directory, registry and tool path from [tests/support](../tests/support/). Add a Bash function to the relevant suite and register its name in [integration.rs](../tests/integration.rs). Rust runs the cases independently and prints captured output on failure. Use explicit `|| fail_assertion` for Bash conditions so macOS Bash 3.2 reports failures reliably.

Keep browser interactions in [dashboard.ts](../tests/e2e/dashboard.ts). Exercise transport behavior in [control.ts](../tests/integration/control.ts) and [live.ts](../tests/integration/live.ts) with the [Rust device double](../crates/native/src/double.rs). It runs inside the worker when the test binary has the `test-driver` feature and the sandbox sets `SIMGLEIS_TEST_DEVICE`. The Bash launchers prepare the fixture and server before invoking Bun. No TypeScript build step is required.
