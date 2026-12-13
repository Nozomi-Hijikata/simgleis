import { afterEach, expect, test, vi } from "vitest";
import { subscribe } from "./video";

class Socket {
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
  for (const delay of [500, 1000, 2000, 0]) {
    Socket.all.at(-1)?.onclose();
    vi.advanceTimersByTime(delay);
  }
  expect(Socket.all).toHaveLength(4);
  first();
  const stop = watch();
  expect(Socket.all).toHaveLength(5);
  stop();
});
