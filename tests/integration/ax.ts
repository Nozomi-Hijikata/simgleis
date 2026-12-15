import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { writeFileSync, unlinkSync } from "node:fs";
const [binary, lane] = process.argv.slice(2);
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
// Check the public output against fixed examples.
function inspect(tree: unknown[]) {
  writeFileSync("ax-tree.json", JSON.stringify(tree));
  try {
    return JSON.parse(
      execFileSync(binary, ["inspect", "--lane", lane], { encoding: "utf8" }),
    );
  } finally {
    unlinkSync("ax-tree.json");
  }
}

function expectedButton(path: string) {
  return {
    id: path,
    path,
    type: "Button",
    role: "button",
    label: "Continue",
    value: "",
    enabled: false,
    frame: button.frame,
  };
}

const screen = { width: 390, height: 844 };
assert.deepEqual(inspect([root, button]), {
  screen,
  elements: [
    expectedButton("0.0.0"),
    { ...expectedButton("0.0.1"), id: "next", value: "2", enabled: true },
    { ...expectedButton("0.2"), frame: { ...frame, x: 0.5 } },
    expectedButton("1"),
  ],
});
assert.deepEqual(inspect([{ ...root, children: Array(502).fill(button) }]), {
  screen,
  elements: Array.from({ length: 500 }, (_, i) => expectedButton(`0.${i}`)),
});
