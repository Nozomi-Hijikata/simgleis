import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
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

test("preserve rejected input and any newer draft when a reply arrives", async () => {
  vi.stubGlobal(
    "fetch",
    vi.fn().mockImplementation(async () => new Response("frame")),
  );
  vi.stubGlobal("URL", { createObjectURL: () => "blob:frame", revokeObjectURL: vi.fn() });
  const pending = Promise.withResolvers<{ dispatchMs: number }>();
  const send = vi
    .spyOn(control, "send")
    .mockRejectedValueOnce(Error("Unconfirmed"))
    .mockReturnValueOnce(pending.promise)
    .mockResolvedValue({ dispatchMs: 1 });
  render(
    <Detail
      lane={lane}
      lanes={[lane]}
      open={vi.fn()}
      refresh={0}
      live={false}
      viewOnly={false}
      online
      busy={false}
      setBusy={vi.fn()}
      back={vi.fn()}
    />,
  );
  await screen.findByRole("img");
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
