import { afterEach, expect, test, vi } from "vitest";
import { snapshot } from "./http";

afterEach(() => {
  vi.unstubAllGlobals();
});

test("cancel queued captures immediately without borrowing another HTTP slot", async () => {
  const active: Array<() => void> = [];
  const fetchMock = vi.fn(
    () =>
      new Promise<Response>((resolve) =>
        active.push(() => resolve(new Response(null, { status: 204 }))),
      ),
  );
  vi.stubGlobal("fetch", fetchMock);
  const request = (name: string, signal = new AbortController().signal) =>
    snapshot(name, "v1", signal);
  const running = Array.from({ length: 4 }, (_, i) => request(String(i)));
  const controller = new AbortController();
  const skipped = request("hidden", controller.signal);
  const next = request("visible");
  controller.abort();
  await expect(skipped).rejects.toMatchObject({ name: "AbortError" });
  expect(fetchMock).toHaveBeenCalledTimes(4);
  active.shift()?.();
  await running[0];
  expect(fetchMock).toHaveBeenCalledTimes(5);
  for (const finish of active) finish();
  await Promise.all([...running, next]);
});

test("send the frame tag and keep the previous image on a 204 response", async () => {
  const fetchMock = vi.fn().mockResolvedValue(new Response(null, { status: 204 }));
  vi.stubGlobal("fetch", fetchMock);
  expect(await snapshot("buyer", "v1", new AbortController().signal, "frame")).toBeNull();
  expect(fetchMock.mock.calls[0][1].headers["X-Simgleis-Frame"]).toBe("frame");
});
