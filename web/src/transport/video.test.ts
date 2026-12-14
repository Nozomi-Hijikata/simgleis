import { afterEach, expect, test, vi } from "vitest";
import { hasVideo, prioritize, subscribe } from "./video";

class Socket {
  static OPEN = 1;
  readyState = 1;
  onmessage = async (_event: { data: Blob }) => {};
  static all: Socket[] = [];
  close = vi.fn();
  send = vi.fn();
  onclose = () => {};
  constructor() {
    Socket.all.push(this);
  }
}
const lane = { name: "buyer", lease: "first" };
function watch(lease = lane.lease) {
  return subscribe({ ...lane, lease }, vi.fn(), vi.fn());
}
afterEach(() => {
  vi.advanceTimersByTime(2000);
  vi.useRealTimers();
  vi.unstubAllGlobals();
  Socket.all = [];
});
test("share a socket across short transitions but isolate generations", () => {
  vi.useFakeTimers();
  vi.stubGlobal("WebSocket", Socket);
  const first = watch();
  const second = watch();
  first();
  second();
  vi.advanceTimersByTime(1000);
  const back = watch();
  expect(Socket.all).toHaveLength(1);
  const next = watch("next");
  expect(Socket.all).toHaveLength(2);
  vi.advanceTimersByTime(2000);
  expect(Socket.all[0].close).not.toHaveBeenCalled();
  back();
  next();
  vi.advanceTimersByTime(1600);
  for (const socket of Socket.all) expect(socket.close).toHaveBeenCalledTimes(1);
});
test("refresh starts a new socket after retries run out", () => {
  vi.useFakeTimers();
  vi.stubGlobal("WebSocket", Socket);
  const first = watch();
  for (const delay of [601, 1201, 2401, 0]) {
    Socket.all.at(-1)?.onclose();
    vi.advanceTimersByTime(delay);
  }
  expect(Socket.all).toHaveLength(4);
  first();
  const stop = watch();
  expect(Socket.all).toHaveLength(5);
  stop();
});
function mockFrames() {
  vi.useFakeTimers();
  vi.stubGlobal("WebSocket", Socket);
  vi.stubGlobal(
    "Image",
    class {
      async decode() {}
    },
  );
  vi.stubGlobal("URL", { createObjectURL: () => "blob:test", revokeObjectURL: vi.fn() });
}

test.each([1, 8])("share the frame budget with %i boosted tiles", async (count) => {
  mockFrames();
  const stops = Array.from({ length: 8 }, (_, i) =>
    subscribe({ ...lane, lease: String(i) }, vi.fn(), vi.fn(), 1000 / 12),
  );
  for (let i = 0; i < count; i++) prioritize(String(i));
  await Promise.all(Socket.all.map((ws) => ws.onmessage({ data: new Blob() })));
  vi.advanceTimersByTime(40);
  expect(Socket.all[0].send).toHaveBeenCalledTimes(count === 1 ? 1 : 0);
  expect(Socket.all[7].send).not.toHaveBeenCalled();
  vi.advanceTimersByTime(80);
  for (const ws of Socket.all) expect(ws.send).toHaveBeenCalledTimes(1);
  for (const stop of stops) stop();
});
test("expedite one pending request and reject stale frames", async () => {
  mockFrames();
  const stop = subscribe(lane, vi.fn(), vi.fn(), 100);
  const ws = Socket.all[0];
  await ws.onmessage({ data: new Blob() });
  expect(hasVideo(lane.lease)).toBe(true);
  prioritize(lane.lease);
  prioritize(lane.lease);
  vi.advanceTimersByTime(2100);
  expect(ws.send).toHaveBeenCalledTimes(1);
  expect(hasVideo(lane.lease)).toBe(false);
  stop();
});

test("recover a visible feed after the fast retries and stop on unsubscribe", () => {
  vi.useFakeTimers();
  vi.stubGlobal("WebSocket", Socket);
  const random = vi.spyOn(Math, "random").mockReturnValue(0.5);
  const stop = watch();
  try {
    for (const delay of [500, 1000, 2000, 15000]) {
      const count = Socket.all.length;
      Socket.all.at(-1)?.onclose();
      vi.advanceTimersByTime(delay - 1);
      expect(Socket.all).toHaveLength(count);
      vi.advanceTimersByTime(1);
      expect(Socket.all).toHaveLength(count + 1);
    }
    Socket.all.at(-1)?.onclose();
    stop();
    vi.advanceTimersByTime(30000);
    expect(Socket.all).toHaveLength(5);
  } finally {
    random.mockRestore();
  }
});
