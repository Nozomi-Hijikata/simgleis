# Local development

Install Rust 1.90+ through rustup, Git, Bash 3.2+, curl, jq 1.6+, Node.js 22 or 24, Bun 1.3+ and the following tools. Run these commands from a clone of the repository.

```sh
brew install just jq lefthook betterleaks
just setup
just --list
```

Tests use Bash, curl and jq. The browser suite uses Node.js and Chromium. Linux benchmarks require Node.js and the locked Bun dependencies. Setup adds rustfmt and Clippy to the active Rust toolchain, installs locked Bun dependencies and registers hooks in this checkout. Linux contributors can install the same tools from their upstream releases. No Xcode installation is needed to run the local checks.

| Recipe | Behavior |
| --- | --- |
| `just fmt` | Rewrite Rust and dashboard sources using rustfmt and the pinned Prettier. |
| `just fmt-check` | Report formatting differences without writing files. |
| `just lint` | Run Cargo check and Clippy on all targets with the lockfile. |
| `just test` | Exercise the real binary with temporary simulator doubles. |
| `just secrets` | Scan tracked and non-ignored untracked working files with Betterleaks. Skip symlinks and deleted files. |
| `just staged` | Scan staged changes with Betterleaks. Output is redacted. |
| `just check` | Run formatting checks, lint, working-file scanning and tests. |
| `just browser` | Run the eight-device dashboard regression test. |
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

Pre-commit checks the staged diff for secrets and runs the whole-project formatting check when Rust or dashboard files are staged. Formatting checks read working files. Review partially staged changes with `git diff --cached`. Pre-push runs lint and tests. These are local hooks. Use `lefthook run pre-commit` and `lefthook run pre-push --all-files` to exercise them directly.

Betterleaks 1.x uses the staged Git scanner. Versions with `stdin --git-diff` use a zero-context Git patch. Neither recipe scans history. To update a checkout, run `git pull --ff-only` followed by `just setup`.

## Browser tests

```sh
bun run playwright install chromium
just browser
```

Set `CHROMIUM` to a local executable to reuse an installed browser. The test launches a loopback server with eight temporary lanes and synthetic images. It checks narrow and wide layouts, unchanged frames, filtering, Focus, Follow, switching devices and single-tap dispatch. A local protocol double exercises eight concurrent video subscriptions, slow viewers, lease retirement, view-only restrictions, input connection reuse, rejection, dropped acknowledgements, repeated taps, reconnects, shared viewers and benchmark output. Run [native validation](validation.md) on a Mac before drawing conclusions about Simulator latency.
