import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { Lane } from "@/generated/protocol";
import { Screen } from "./Screen";

const lane: Lane = {
  name: "buyer",
  lease: "v1",
  device: "iPhone",
  runtime: "iOS",
  state: "ready",
  shared: false,
  controllable: true,
  expires: 0,
  owner: null,
  udid: null,
};
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});
test("a snapshot dispatches normalized coordinates only when armed", async () => {
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      disconnect() {}
    },
  );
  vi.stubGlobal("fetch", vi.fn().mockResolvedValue(new Response("sample")));
  vi.stubGlobal("URL", { createObjectURL: () => "blob:frame", revokeObjectURL: vi.fn() });
  const onTap = vi.fn();
  const props = { lane, detail: true, interval: 0, live: false, refresh: 0, onTap };
  const view = render(<Screen {...props} />);
  const image = await screen.findByRole("img", { name: "buyer screen" });
  image.getBoundingClientRect = () => new DOMRect(10, 15, 100, 200);
  fireEvent.click(image, { clientX: 35, clientY: 115 });
  expect(onTap).not.toHaveBeenCalled();
  view.rerender(<Screen {...props} armed />);
  fireEvent.click(image, { clientX: 35, clientY: 115 });
  expect(onTap).toHaveBeenCalledWith(0.25, 0.5);
});
