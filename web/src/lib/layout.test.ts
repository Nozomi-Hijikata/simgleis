import { expect, test } from "vitest";
import type { Lane } from "@/generated/protocol";
import { gridSize, visible } from "./layout";

const lane: Lane = {
  lease: "v1",
  name: "checkout",
  device: "iPhone-17",
  runtime: "iOS-26",
  owner: { agent: "buyer", worktree: "/a" },
  shared: false,
  state: "ready",
  expires: 0,
  udid: "device",
  controllable: true,
};
test("reserve readable tile width even with a manual column count", () => {
  expect(gridSize(8, 310, 600, 8).columns).toBe(1);
  expect(gridSize(8, 1400, 800, 4).columns).toBe(4);
});
test("avoid a single vertical strip at desktop widths", () => {
  for (const width of [1024, 1280, 1440, 1920, 2400]) {
    const layout = gridSize(8, width, 640, 0);
    expect(layout.columns).toBeGreaterThanOrEqual(4);
    expect(layout.height * Math.ceil(8 / layout.columns)).toBeLessThanOrEqual(640);
  }
});
test("filter by normalized model, agent and worktree", () => {
  for (const q of ["IPHONE 17", "buyer", "/a"]) expect(visible([lane], q, [])).toEqual([lane]);
});
test("ignore unavailable lanes and keep user ordering", () => {
  const second = { ...lane, name: "inventory" };
  expect(visible([lane, { ...lane, controllable: false }, second], "", ["inventory"])).toEqual([
    second,
    lane,
  ]);
});
