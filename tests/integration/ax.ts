// Feed both implementations the same immutable native tree. A second device
// read would introduce animation and timing differences.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { writeFileSync, unlinkSync } from "node:fs";
import { join } from "node:path";
const [binary, lane] = process.argv.slice(2);
const { normalizeAxTree } = await import(
  join(import.meta.dir, "../../node_modules/serve-sim/src/ax.ts")
);
const frame = { x: 0, y: 0, width: 390, height: 844 };
const button = {
  type: "Button",
  role_description: "button",
  AXUniqueId: null,
  AXLabel: "Continue",
  AXValue: null,
  enabled: false,
  frame: { x: 25, y: 50, width: 150, height: 60 },
  children: [],
};
const group = {
  ...button,
  type: "Group",
  role_description: " group ",
  AXLabel: "",
  frame: { ...frame, width: 370 },
  children: [
    button,
    { ...button, enabled: true, AXUniqueId: "next", AXValue: "2" },
  ],
};
const root = {
  ...button,
  type: "Application",
  role_description: "application",
  frame,
  children: [
    group,
    { ...button, frame: { ...frame, x: 0.25 } },
    { ...button, frame: { ...frame, x: 0.5 } },
  ],
};
for (const tree of [
  [root, button],
  [{ ...root, children: Array(502).fill(button) }],
]) {
  writeFileSync("ax-tree.json", JSON.stringify(tree));
  try {
    const result = JSON.parse(
      execFileSync(binary, ["inspect", "--lane", lane], { encoding: "utf8" }),
    );
    assert.deepEqual(result, normalizeAxTree(tree));
  } finally {
    unlinkSync("ax-tree.json");
  }
}
