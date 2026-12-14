# Verify your first tap

[Guides](README.md) · [MCP setup](mcp.md) · [Use your own app](guides/start.md)

Use the included buyer app to prove that one action reached the intended simulator. The button stays visible after a tap. The counter lets you detect a duplicate even when the destination looks correct.

## Prepare the buyer app

Use a fresh checkout on an Apple Silicon Mac with the [demo prerequisites](../README.md#try-two-simulators). Run the commands from the repository root. Keep this shell open and start the client in the same checkout.

```sh
bun install --frozen-lockfile
bash scripts/demo.sh --prepare-only
export PATH="$PWD/target/release:$PWD/node_modules/.bin:$PATH"
export SIMGLEIS_AGENT=buyer
simgleis status
```

Preparation builds the CLI and fixture and validates the plan. If an existing buyer lane contains work you need, choose another agent name in both your shell and client. Continue only with a disposable lane.

```sh
simgleis up
simgleis install "$PWD/build/LaneFixture.app"
simgleis launch dev.simgleis.LaneFixture -- --scenario buyer
simgleis wait buyer.open --enabled
simgleis observe --compact
```

Check for `buyer.open` and `buyer.count.0`. Stop if `buyer.cart` is already present or the count is different. For a visual check, run `simgleis dashboard --view-only` in a second shell with the same environment. Open the printed localhost URL and keep it private.

## Choose one way to tap

### From a shell

```sh
simgleis --json-errors tap-id buyer.open --wait-for buyer.cart --observe
```

### From an agent

[Configure the client](mcp.md#configure-one-client) with the absolute path printed by `command -v simgleis` and agent `buyer`. Keep the checkout's `node_modules/.bin` on its PATH. Use this request instead of the shell tap.

> Resume my active buyer lane. Stop unless buyer.count.0 and exactly one buyer.open are visible and buyer.cart is absent. Call tap_id once with id buyer.open and waitFor buyer.cart. Report whether buyer.count.1 and buyer.cart appeared. If anything fails, observe and report without tapping again.

## Check the result independently

```sh
simgleis wait buyer.count.1
simgleis observe --compact | jq -e '
  [.elements[].id] | contains(["buyer.cart", "buyer.count.1"])'
simgleis graph
```

The filter should print `true`. The transition should appear in the graph if `graphSaved` was true. If the command times out, check `simgleis inspect` and the visible counter before proceeding. See [recovery](guides/recover.md).

## End or continue

Stop the dashboard with Ctrl-C. To keep working, run `simgleis resume` in the original shell. To delete the disposable device and its data, run the following in that shell.

```sh
simgleis release
simgleis status
```

For two simultaneous roles, try the [interactive demo](../README.md#try-two-simulators). It manages its own temporary lanes and cleanup.
