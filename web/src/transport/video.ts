import type { Lane } from "@/generated/protocol";
import { token } from "./http";
// Each subscription owns at most one decode, one pending request and one retry.
// A reconnect only resumes video. Input never travels over this socket.
export function subscribe(
  { name, lease }: Pick<Lane, "name" | "lease">,
  display: (image: HTMLImageElement, url: string, fps?: number) => void,
  disconnected: (retry: boolean) => void,
  interval = 0,
) {
  let active = true,
    socket: WebSocket | null,
    timer: number | undefined,
    next: number | undefined,
    failures = 0;
  function close() {
    clearTimeout(timer);
    clearTimeout(next);
    const old = socket;
    socket = null;
    old?.close();
  }
  function connect() {
    if (!active) return;
    const ws = new WebSocket(`ws://${location.host}/ws/v1/video/${encodeURIComponent(name)}`);
    socket = ws;
    let since = 0,
      samples = 0,
      first = 0;
    function fail() {
      if (socket !== ws) return;
      close();
      const retry = failures < 3;
      disconnected(retry);
      if (retry) timer = window.setTimeout(connect, 500 * 2 ** failures++);
    }
    function watch() {
      clearTimeout(timer);
      timer = window.setTimeout(fail, 15000);
    }
    watch();
    ws.onopen = () => {
      if (socket === ws) ws.send(JSON.stringify({ name, lease, token }));
    };
    ws.onclose = fail;
    ws.onmessage = async ({ data }) => {
      if (socket !== ws) return;
      const start = performance.now();
      const image = new Image();
      image.alt = `${name} screen`;
      const url = URL.createObjectURL(data.slice(0, data.size, "image/jpeg"));
      image.src = url;
      try {
        await image.decode();
      } catch {
        URL.revokeObjectURL(url);
        fail();
        return;
      }
      if (socket !== ws) {
        URL.revokeObjectURL(url);
        return;
      }
      const now = performance.now();
      if (!first) {
        first = since = now;
      }
      if (now - first > 10000) failures = 0;
      let fps: number | undefined;
      if (now - since >= 1000) {
        fps = Math.round((samples * 1000) / (now - since));
        since = now;
        samples = 0;
      }
      samples++;
      display(image, url, fps);
      watch();
      const request = () => {
        if (socket === ws && ws.readyState === WebSocket.OPEN) ws.send("next");
      };
      const delay = interval - (now - start);
      if (delay > 0) next = window.setTimeout(request, delay);
      else request();
    };
  }
  connect();
  return () => {
    active = false;
    close();
  };
}
