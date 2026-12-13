# Local development

Install Rust 1.90+ through rustup, Git, Bash 3.2+, curl, jq 1.6+, Bun 1.3+ and the following tools. Run these commands from a clone of the repository.

```sh
brew install just jq lefthook betterleaks
just setup
just --list
```

Bun executes the TypeScript tests and Linux benchmark helper directly. Install Node.js 22 or 24 for the native serve-sim helper on macOS. Setup adds rustfmt and Clippy to the active Rust toolchain, installs locked Bun dependencies and registers hooks in this checkout. Linux contributors can install the same tools from their upstream releases. No Xcode installation is needed to run the local checks.

| Recipe | Behavior |
| --- | --- |
| `just fmt` | Rewrite Rust and dashboard sources using rustfmt and the pinned Prettier. |
| `just fmt-check` | Report formatting differences without writing files. |
| `just lint` | Run Cargo check and Clippy on all targets with the lockfile. |
| `just typecheck` | Run TypeScript in strict mode without emitting JavaScript. |
| `just test` | Run unit and integration suites. |
| `just secrets` | Scan tracked and non-ignored untracked working files with Betterleaks. Skip symlinks and deleted files. |
| `just staged` | Scan staged changes with Betterleaks. Output is redacted. |
| `just check` | Run formatting, lint, type checks, working-file scanning and the browser-free tests. |
| `just check-all` | Include the Chromium E2E suite in `just check`. |
| `just bench 2 20` | Measure first and warm taps on Simulator lanes (macOS) or process doubles (Linux). |
| `just bench-compare OLD NEW` | Compare two report files. |
| `just stats` / `just trace` | Summarize local operations or export their timeline. |
| `just profile dashboard` | Record an optimized build with Samply on macOS or perf on Linux. See [performance](performance.md). |
| `just demo 4` | Start four demo devices on a Mac. Set `SIMGLEIS_MAX_LANES=8` for eight devices if memory permits. |
| `just dashboard --view-only` | View existing devices using the checkout binary. |
| `just install` | Install the current working tree with Cargo. |
| `just update` | Install the latest GitHub main with Cargo. This leaves your checkout unchanged. |

## Hooks

Follow the [repository commit rules](../AGENTS.md#commits). After pulling changes to the hook configuration, run `lefthook install`. The commit-msg hook reads the first line of Git's message file. Check a draft with `bash scripts/commit_msg.sh /path/to/message`. Run `just test` to exercise accepted and rejected subjects.

Pre-commit checks the staged diff for secrets and runs the whole-project formatting check when Rust or dashboard files are staged. Formatting checks read working files. Review partially staged changes with `git diff --cached`. Pre-push runs lint, TypeScript checks and the browser-free tests. These are local hooks. Use `lefthook run pre-commit` and `lefthook run pre-push --all-files` to exercise them directly.

Betterleaks 1.x uses the staged Git scanner. Versions with `stdin --git-diff` use a zero-context Git patch. Neither recipe scans history. To update a checkout, run `git pull --ff-only` followed by `just setup`.

## Test pyramid

Choose the lowest layer that can reproduce a failure.

| Layer | Command | Scope |
| --- | --- | --- |
| Unit | `just unit` | Pure Rust tests beside the implementation in [src](../src/). Cover plan validation, device identity, lease access, coordinate transforms, accessibility targets and frame parsing. No simulator, sockets or subprocess fixtures. |
| Integration | `just integration` | [Process contracts](../tests/integration.rs) run the compiled CLI against isolated registries, real SQLite and simulator doubles. [Additional checks](../tests/integration/) cover WebSocket behavior, benchmark reports, commit rules and profiler selection. |
| Browser E2E | `just e2e` | [Playwright](../tests/e2e/) drives Chromium against the embedded dashboard. Eight synthetic lanes cover narrow and wide layouts, filtering, navigation, live reconnects, taps and handoff to the CLI. |
| Native E2E | `just e2e-native` | Run the [UIKit fixture](../fixture/LaneFixture.swift) on iOS Simulators with Xcode on Apple Silicon. This separate stress run creates disposable devices. See [native validation](validation.md). |

Install Chromium once with `bun run --bun playwright install chromium` or point `CHROMIUM` at a browser executable. The older `just browser` command is an alias for `just e2e`. Native E2E is separate from `just check-all`.

### Focused reruns

```sh
cargo test --locked --bin simgleis batch::plan
cargo test --locked --test integration registry::migrate_registry
cargo test --locked --test integration input::
cargo build --locked
bash tests/integration/transport.sh target/debug/simgleis
bash tests/integration/benchmark.sh target/debug/simgleis
```

Each process case gets a temporary working directory, registry and tool path from [tests/support](../tests/support/). Add a Bash function to the relevant suite and register its name in [integration.rs](../tests/integration.rs). Rust runs the cases independently and prints captured output on failure. Use explicit `|| fail_assertion` for Bash conditions so macOS Bash 3.2 reports failures reliably.

Keep browser interactions in [dashboard.ts](../tests/e2e/dashboard.ts). Exercise transport behavior in [live.ts](../tests/integration/live.ts) with the shared [TypeScript helper](../tests/support/transport.ts). The Bash launchers prepare the fixture and server before invoking Bun. No TypeScript build step is required.
