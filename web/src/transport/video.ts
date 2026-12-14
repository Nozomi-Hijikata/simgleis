import type { Lane } from "@/generated/protocol";
import { token } from "./http";

// Each subscription owns at most one decode, one pending request and one retry.
// A reconnect only resumes video. Input never travels over this socket.
function stream(
  { name, lease }: Pick<Lane, "name" | "lease">,
  display: (image: HTMLImageElement, url: string, fps?: number) => void,
  disconnected: (retry: boolean) => void,
  interval: () => number,
) {
  let active = true,
    socket: WebSocket | null,
    timer: number | undefined,
    next: number | undefined,
    failures = 0;
  let wake: (() => void) | undefined;
  function close() {
    wake = undefined;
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
      const delay = retry ? 500 * 2 ** failures++ : 15000;
      timer = window.setTimeout(connect, delay * (0.8 + Math.random() * 0.4));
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
        wake = undefined;
        if (socket === ws && ws.readyState === WebSocket.OPEN) ws.send("next");
      };
      const delay = interval() - (now - start);
      if (delay > 0) {
        wake = request;
        next = window.setTimeout(request, delay);
      } else request();
    };
  }
  connect();
  return {
    stop() {
      active = false;
      close();
    },
    boost() {
      clearTimeout(next);
      wake?.();
    },
  };
}

type Listener = {
  display: Parameters<typeof stream>[1];
  disconnected: Parameters<typeof stream>[2];
  interval: number;
};
type Feed = {
  last?: [HTMLImageElement, string, number?];
  listeners: Set<Listener>;
  stop: () => void;
  timer?: number;
  failed: boolean;
  received: number;
  boostUntil: number;
  boost: () => void;
};
const feeds = new Map<string, Feed>();
export function hasVideo(lease: string) {
  const feed = feeds.get(lease);
  return Boolean(feed?.listeners.size && feed.last && performance.now() - feed.received < 2000);
}
export function prioritize(lease: string) {
  const feed = feeds.get(lease);
  if (feed) {
    feed.boostUntil = performance.now() + 500;
    feed.boost();
  }
}
function clear(feed: Feed) {
  if (feed.last) URL.revokeObjectURL(feed.last[1]);
  feed.last = undefined;
}
function close(key: string, feed: Feed) {
  clearTimeout(feed.timer);
  feed.stop();
  clear(feed);
  feeds.delete(key);
}
function start(lane: Pick<Lane, "name" | "lease">) {
  const feed: Feed = {
    listeners: new Set(),
    failed: false,
    received: 0,
    boostUntil: 0,
    boost: () => {},
    stop: () => {},
  };
  const connection = stream(
    lane,
    (image, url, fps) => {
      feed.received = performance.now();
      feed.failed = false;
      const old = feed.last;
      feed.last = [image, url, fps];
      for (const l of feed.listeners) l.display(image, url, fps);
      if (old) URL.revokeObjectURL(old[1]);
    },
    (retry) => {
      clear(feed);
      feed.failed = !retry;
      for (const l of feed.listeners) l.disconnected(retry);
    },
    () => {
      if (!feed.listeners.size) return 500;
      const min = Math.min(...Array.from(feed.listeners, (l) => l.interval));
      // Bound total grid decode work while preserving full rate in Detail.
      if (min === 0) return 0;
      const now = performance.now();
      let weight = 0;
      for (const f of feeds.values()) {
        if (f.listeners.size) weight += now < f.boostUntil ? 3 : 1;
      }
      return now < feed.boostUntil
        ? Math.max(1000 / 30, (1000 * weight) / (3 * 96))
        : Math.max(min, (1000 * weight) / 96);
    },
  );
  return Object.assign(feed, connection);
}

export function subscribe(
  lane: Pick<Lane, "name" | "lease">,
  display: Listener["display"],
  disconnected: Listener["disconnected"],
  interval = 0,
) {
  const key = lane.lease;
  let feed = feeds.get(key);
  if (feed?.failed && !feed.listeners.size) {
    close(key, feed);
    feed = undefined;
  }
  if (!feed) {
    feed = start(lane);
    feeds.set(key, feed);
  }
  clearTimeout(feed.timer);
  const current = feed;
  const listener = { display, disconnected, interval };
  current.listeners.add(listener);
  if (current.last) display(...current.last);
  return () => {
    current.listeners.delete(listener);
    if (current.listeners.size) return;
    if (document.hidden || current.failed) close(key, current);
    else current.timer = window.setTimeout(() => close(key, current), 1500);
  };
}
document.addEventListener("visibilitychange", () => {
  if (document.hidden) for (const [key, feed] of feeds) if (!feed.listeners.size) close(key, feed);
});
