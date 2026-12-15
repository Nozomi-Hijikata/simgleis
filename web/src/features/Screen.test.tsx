import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, expect, test, vi } from "vitest";
import type { Lane } from "@/generated/protocol";
import { control } from "@/transport/control";
import { Detail } from "./Detail";
import { Screen } from "./Screen";

const lane: Lane = {
  app: null,
  name: "buyer",
  lease: "v1",
  device: "iPhone",
  runtime: "iOS",
  state: "ready",
  shared: false,
  controllable: true,
  prunable: false,
  retention: "standard",
  reclaimAt: null,
  suspended: false,
  diskBytes: null,
  expires: 0,
  owner: null,
  udid: null,
};
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});
test("a snapshot dispatches normalized coordinates only when armed", async () => {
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

function DetailHarness() {
  const [busy, setBusy] = useState(false);
  return (
    <Detail
      lane={lane}
      lanes={[lane]}
      open={vi.fn()}
      refresh={0}
      live={false}
      viewOnly={false}
      online
      busy={busy}
      setBusy={setBusy}
      back={vi.fn()}
    />
  );
}

async function renderDetail() {
  vi.stubGlobal(
    "fetch",
    vi.fn().mockImplementation(async () => new Response("frame")),
  );
  vi.stubGlobal("URL", { createObjectURL: () => "blob:frame", revokeObjectURL: vi.fn() });
  render(<DetailHarness />);
  return screen.findByRole("img");
}

test("tap mode ignores further input until acknowledgement and disarms on failure", async () => {
  const pending = Promise.withResolvers<{ dispatchMs: number }>();
  const send = vi.spyOn(control, "send").mockReturnValue(pending.promise);
  const image = await renderDetail();
  const tap = screen.getByRole("button", { name: "Tap" });
  fireEvent.click(tap);
  fireEvent.click(image);
  expect(tap.getAttribute("aria-pressed")).toBe("true");
  fireEvent.click(image);
  fireEvent.keyDown(image, { key: "Enter" });
  expect(send).toHaveBeenCalledTimes(1);
  await act(async () => pending.reject(Error("Unconfirmed")));
  expect(tap.getAttribute("aria-pressed")).toBe("false");
  fireEvent.click(image);
  expect(send).toHaveBeenCalledTimes(1);
});

test("preserve rejected input and any newer draft when a reply arrives", async () => {
  const pending = Promise.withResolvers<{ dispatchMs: number }>();
  const send = vi
    .spyOn(control, "send")
    .mockRejectedValueOnce(Error("Unconfirmed"))
    .mockReturnValueOnce(pending.promise)
    .mockResolvedValue({ dispatchMs: 1 });
  await renderDetail();
  const input = screen.getByLabelText<HTMLInputElement>("Keyboard input");
  const button = screen.getByLabelText("Send text");
  fireEvent.change(input, { target: { value: "first" } });
  fireEvent.click(button);
  await screen.findByText(/Unconfirmed/);
  expect(input.value).toBe("first");
  fireEvent.click(button);
  fireEvent.change(input, { target: { value: "second" } });
  await act(async () => pending.resolve({ dispatchMs: 1 }));
  expect(input.value).toBe("second");
  await act(async () => {
    fireEvent.click(button);
  });
  expect(input.value).toBe("");
  expect(send).toHaveBeenCalledTimes(3);
});
