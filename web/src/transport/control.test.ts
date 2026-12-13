import { afterEach, expect, test, vi } from "vitest";
import type { Command } from "@/generated/protocol";
import { Control } from "./control";

const tap: Command = {
  method: "input.tap",
  params: { lane: "buyer", lease: "v1", x: 0.3, y: 0.2, raw: false },
};
class Socket {
  static OPEN = 1;
  static sockets: Socket[] = [];
  readyState = 1;
  sends: string[] = [];
  onopen = () => {};
  onclose = () => {};
  onmessage = (_event: { data: string }) => {};
  constructor() {
    Socket.sockets.push(this);
  }
  send(data: string) {
    this.sends.push(data);
  }
  close() {
    this.onclose();
  }
  receive(data: object) {
    this.onmessage({ data: JSON.stringify(data) });
  }
}
function setup() {
  vi.useFakeTimers();
  vi.stubGlobal("WebSocket", Socket);
  const control = new Control(),
    refresh = vi.fn();
  const stop = control.start(vi.fn(), refresh);
  const socket = Socket.sockets[0];
  socket.onopen();
  socket.receive({ id: 0, result: { viewOnly: false } });
  return { control, socket, stop, refresh };
}
afterEach(() => {
  Socket.sockets = [];
  vi.useRealTimers();
  vi.unstubAllGlobals();
});
test("correlate out of order acknowledgements", async () => {
  const { control, socket, stop, refresh } = setup();
  const a = control.send(tap),
    b = control.send({ ...tap, params: { ...tap.params, lane: "seller" } });
  socket.receive({ id: 2, result: { dispatchMs: 7 } });
  socket.receive({ method: "lane.updated" });
  socket.receive({ id: 1, result: { dispatchMs: 15 } });
  expect(await a).toEqual({ dispatchMs: 15 });
  expect(await b).toEqual({ dispatchMs: 7 });
  expect(refresh).toHaveBeenCalledTimes(2);
  stop();
});
test("reconnect without replaying unconfirmed input", async () => {
  const { control, socket, stop } = setup();
  const sent = control.send(tap);
  socket.close();
  await expect(sent).rejects.toThrow("No confirmation");
  vi.advanceTimersByTime(501);
  const second = Socket.sockets[1];
  second.onopen();
  second.receive({ id: 0, result: {} });
  expect(second.sends).toHaveLength(1);
  expect(JSON.parse(second.sends[0]).method).toBe("session.open");
  stop();
});
test("reject missing acknowledgements without retry", async () => {
  const { control, socket, stop } = setup();
  const sent = control.send(tap);
  vi.advanceTimersByTime(15001);
  await expect(sent).rejects.toThrow("No confirmation");
  expect(socket.sends.filter((s) => s.includes("input.tap"))).toHaveLength(1);
  stop();
});
