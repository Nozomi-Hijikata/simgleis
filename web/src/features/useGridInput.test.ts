import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { Lane } from "@/generated/protocol";
import { control } from "@/transport/control";
import { prioritize } from "@/transport/video";
import { useGridInput } from "./useGridInput";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});
vi.mock("@/transport/video", () => ({ hasVideo: () => true, prioritize: vi.fn() }));
const lanes = ["one", "two", "three"].map((name) => ({ name, lease: name })) as Lane[];
test("sync taps only target selected leases and never retry uncertain replies", async () => {
  const sends = vi
    .spyOn(control, "send")
    .mockResolvedValueOnce({ dispatchMs: 5 })
    .mockRejectedValueOnce(Error("No confirmation"));
  const { result } = renderHook(() => useGridInput(lanes, ["one", "three"], true, 0));
  act(() => result.current.toggle());
  await act(async () => result.current.tap(lanes[0], 0.25, 0.4));
  expect(sends.mock.calls.map(([c]) => c.params)).toEqual(
    ["one", "three"].map((lane) => ({ lane, lease: lane, x: 0.25, y: 0.4, raw: true })),
  );
  expect(result.current.armed).toBe(false);
  expect(prioritize).toHaveBeenCalledTimes(1);
  expect(prioritize).toHaveBeenCalledWith("one");
  expect(result.current.result).toContain("No confirmation");
});
test("changing selected devices disarms sync input", () => {
  const { result, rerender } = renderHook((ids: string[]) => useGridInput(lanes, ids, true, 0), {
    initialProps: ["one"],
  });
  act(() => result.current.toggle());
  rerender(["two"]);
  expect(result.current.armed).toBe(false);
});
