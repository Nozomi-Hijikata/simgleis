import { type Ref, useCallback, useEffect, useImperativeHandle, useRef, useState } from "react";
import type { Lane } from "@/generated/protocol";
import { snapshot } from "@/transport/http";
import { subscribe } from "@/transport/video";
export type ScreenHandle = { capture: () => Promise<void> };
type Props = {
  lane: Lane;
  live: boolean;
  interval: number;
  refresh: number;
  detail?: boolean;
  armed?: boolean;
  paused?: boolean;
  ref?: Ref<ScreenHandle>;
  onTap?: (x: number, y: number) => void;
  onReady?: (ok: boolean) => void;
};

export function Screen({
  lane,
  live,
  interval,
  refresh,
  detail = false,
  armed = false,
  paused = false,
  ref,
  onTap,
  onReady,
}: Props) {
  const host = useRef<HTMLDivElement>(null),
    img = useRef<HTMLImageElement>(null),
    stamp = useRef<HTMLTimeElement>(null);
  const [visible, setVisible] = useState(false),
    [message, setMessage] = useState("Connecting…"),
    [fps, setFps] = useState<number>();
  const frame = useRef<{ url?: string; tag?: string; request?: AbortController }>({});
  const { name, lease } = lane;
  const pause = useRef(paused);
  useEffect(() => {
    pause.current = paused;
    if (paused && !live) frame.current.request?.abort();
  }, [paused, live]);
  useEffect(() => {
    const el = host.current;
    if (!el) return;
    let shown = detail;
    const update = () => setVisible(shown && !document.hidden);
    const obs = detail
      ? null
      : new IntersectionObserver(([entry]) => {
          shown = entry.isIntersecting;
          update();
        });
    obs?.observe(el);
    update();
    document.addEventListener("visibilitychange", update);
    return () => {
      obs?.disconnect();
      document.removeEventListener("visibilitychange", update);
    };
  }, [detail]);
  const show = useCallback(
    (url: string, time: string, first = true) => {
      const prev = frame.current.url;
      frame.current.url = url;
      if (img.current) img.current.src = url;
      if (prev) URL.revokeObjectURL(prev);
      if (!first) return;
      if (stamp.current) stamp.current.textContent = time;
      setMessage("");
      onReady?.(true);
    },
    [onReady],
  );
  const capture = useCallback(async () => {
    const state = frame.current;
    state.request?.abort();
    const controller = new AbortController();
    state.request = controller;
    const { signal } = controller;
    try {
      const r = await snapshot(name, lease, signal, state.tag);
      if (signal.aborted) return;
      const time = new Date().toLocaleTimeString();
      if (!r) {
        if (stamp.current) stamp.current.textContent = time;
        return;
      }
      const { data } = r;
      state.tag = r.tag;
      show(URL.createObjectURL(data), time);
    } catch (e) {
      if (!signal.aborted) {
        state.tag = undefined;
        if (stamp.current) stamp.current.textContent = "";
        setMessage(String(e));
        onReady?.(false);
        throw e;
      }
    } finally {
      if (state.request === controller) state.request = undefined;
    }
  }, [name, lease, show, onReady]);
  useImperativeHandle(ref, () => ({ capture }), [capture]);
  useEffect(
    () => () => {
      const prev = frame.current;
      prev.request?.abort();
      if (prev.url) URL.revokeObjectURL(prev.url);
      frame.current = {};
    },
    [],
  );
  // biome-ignore lint/correctness/useExhaustiveDependencies: Refresh also restarts a failed video subscription.
  useEffect(() => {
    if (!visible) {
      if (live && stamp.current) stamp.current.textContent = "";
      if (detail) {
        setMessage("Paused");
        frame.current.tag = undefined;
        onReady?.(false);
      }
      return;
    }
    if (live) {
      if (stamp.current) stamp.current.textContent = "";
      frame.current.tag = undefined;
      setMessage("Connecting…");
      setFps(undefined);
      onReady?.(false);
      let first = true;
      return subscribe(
        { name, lease },
        (_, url, value) => {
          show(url, "Live", first);
          first = false;
          if (detail && value !== undefined) setFps(value);
        },
        (retry) => {
          first = true;
          if (stamp.current) stamp.current.textContent = "";
          setMessage(retry ? "Reconnecting…" : "Live unavailable · Refresh to retry");
          onReady?.(false);
          setFps(undefined);
        },
        detail ? 0 : 1000 / 12,
      );
    }
    let stopped = false,
      timer: number | undefined;
    async function tick() {
      if (!pause.current && !frame.current.request) await capture().catch(() => {});
      if (!stopped && interval > 0) timer = window.setTimeout(tick, interval);
    }
    tick();
    return () => {
      stopped = true;
      clearTimeout(timer);
      frame.current.request?.abort();
      frame.current.request = undefined;
    };
  }, [visible, live, interval, refresh, name, lease, detail, capture, show, onReady]);
  return (
    <div className="stage" ref={host}>
      {message && (
        <span className="empty" id={detail ? "empty" : undefined}>
          {message}
        </span>
      )}
      <img
        alt={`${name} screen`}
        hidden={!!message}
        id={detail ? "screen" : undefined}
        draggable={false}
        ref={img}
        className={armed ? "armed" : ""}
        onKeyDown={(e) => {
          if (armed && e.key === "Enter" && !e.repeat) onTap?.(0.5, 0.5);
        }}
        tabIndex={armed ? 0 : undefined}
        onClick={(e) => {
          if (!armed) return;
          const r = e.currentTarget.getBoundingClientRect();
          onTap?.((e.clientX - r.left) / r.width, (e.clientY - r.top) / r.height);
        }}
      />
      {detail ? fps !== undefined && live && <span id="fps">{fps} fps</span> : <time ref={stamp} />}
    </div>
  );
}
