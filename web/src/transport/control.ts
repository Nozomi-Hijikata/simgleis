import type { Command } from "@/generated/protocol";
import { token } from "./http";

type Reply = { dispatchMs: number };
type Pending = { resolve: (result: Reply) => void; reject: (error: Error) => void; timer: number };
const uncertain = "No confirmation. Inspect the device before retrying.";
export class Control {
  private socket?: WebSocket;
  private seq = 0;
  private pending = new Map<number, Pending>();
  private ping?: number;
  private ready = false;
  start(connection: (online: boolean) => void, refresh: () => void) {
    let retry: number | undefined,
      failures = 0;
    const connect = () => {
      const ws = new WebSocket(`ws://${location.host}/ws/v1/control`);
      this.socket = ws;
      const deadline = window.setTimeout(() => ws.close(), 5000);
      const heartbeat = window.setInterval(() => {
        if (ws === this.socket && this.ready)
          this.send({ method: "session.ping", params: {} }).catch(() => ws.close());
      }, 15000);
      ws.onopen = () =>
        ws.send(
          JSON.stringify({ jsonrpc: "2.0", method: "session.open", id: 0, params: { token } }),
        );
      ws.onmessage = ({ data }) => {
        if (ws !== this.socket) return;
        const msg = JSON.parse(data);
        if (msg.id === 0 && msg.result) {
          clearTimeout(deadline);
          this.ready = true;
          failures = 0;
          connection(true);
          refresh();
          return;
        }
        if (msg.method === "lane.updated") {
          refresh();
          return;
        }
        const pending = this.pending.get(msg.id);
        if (!pending) return;
        this.pending.delete(msg.id);
        if (msg.id === this.ping) this.ping = undefined;
        clearTimeout(pending.timer);
        if (msg.error) pending.reject(Error(msg.error.message));
        else pending.resolve(msg.result);
      };
      ws.onclose = () => {
        clearTimeout(deadline);
        clearInterval(heartbeat);
        if (ws !== this.socket) return;
        this.reset();
        connection(false);
        retry = window.setTimeout(connect, Math.min(10000, 500 * 2 ** failures++));
      };
    };
    connect();
    return () => {
      clearTimeout(retry);
      this.socket?.close();
      this.socket = undefined;
      this.reset();
    };
  }
  private reset() {
    this.ready = false;
    for (const item of this.pending.values()) {
      clearTimeout(item.timer);
      item.reject(Error(uncertain));
    }
    this.pending.clear();
    this.ping = undefined;
  }
  send(
    command: Command | { method: "session.ping"; params: Record<string, never> },
  ): Promise<Reply> {
    const ws = this.socket;
    const ping = command.method === "session.ping";
    if (
      !this.ready ||
      !ws ||
      ws.readyState !== WebSocket.OPEN ||
      (ping ? this.ping !== undefined : this.pending.size - Number(this.ping !== undefined) >= 16)
    )
      return Promise.reject(Error("Control unavailable. Nothing sent."));
    const id = ++this.seq;
    if (ping) this.ping = id;
    return new Promise((resolve, reject) => {
      const timer = window.setTimeout(
        () => {
          this.pending.delete(id);
          if (ping) this.ping = undefined;
          reject(Error(uncertain));
        },
        command.method === "session.ping" ? 5000 : 15000,
      );
      this.pending.set(id, { resolve, reject, timer });
      ws.send(JSON.stringify({ jsonrpc: "2.0", id, ...command }));
    });
  }
}
export const control = new Control();
