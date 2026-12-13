import { type Ref, useCallback, useEffect, useImperativeHandle, useRef, useState } from "react";
import type { Lane } from "@/generated/protocol";
import { snapshot } from "@/transport/http";
import { subscribe } from "@/transport/video";
import { Bounds } from "./Bounds";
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
  overlay?: string;
  onSwipe?: (from: [number, number], to: [number, number]) => void;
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
  onSwipe,
  overlay,
  onReady,
}: Props) {
  const drag = useRef<{ id: number; from: [number, number]; x: number; y: number } | null>(null);
  const swiped = useRef(false);
  function point(el: HTMLImageElement, x: number, y: number): [number, number] {
    const r = el.getBoundingClientRect();
    const clamp = (n: number) => Math.max(0, Math.min(1, n));
    return [clamp((x - r.left) / r.width), clamp((y - r.top) / r.height)];
  }
  const host = useRef<HTMLDivElement>(null),
    img = useRef<HTMLImageElement>(null),
    stamp = useRef<HTMLTimeElement>(null);
  const [visible, setVisible] = useState(false),
    [message, setMessage] = useState("Connecting…"),
    [fps, setFps] = useState<number>();
  const frame = useRef<{ url?: string; tag?: string; live?: boolean; request?: AbortController }>(
    {},
  );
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
      if (prev && !frame.current.live) URL.revokeObjectURL(prev);
      frame.current.live = time === "Live";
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
      if (prev.url && !prev.live) URL.revokeObjectURL(prev.url);
      frame.current = {};
    },
    [],
  );
  const lastRefresh = useRef(refresh);
  useEffect(() => {
    const manual = refresh !== lastRefresh.current;
    lastRefresh.current = refresh;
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
          setMessage(retry ? "Reconnecting…" : "Live unavailable · Retrying automatically");
          onReady?.(false);
          setFps(undefined);
        },
        detail ? 0 : 1000 / 12,
      );
    }
    let stopped = false,
      timer: number | undefined;
    async function tick(force = false) {
      if ((force || !pause.current) && !frame.current.request) await capture().catch(() => {});
      if (!stopped && interval > 0) timer = window.setTimeout(() => tick(), interval);
    }
    tick(manual);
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
          if (armed && e.key === "Enter" && !e.repeat) {
            e.preventDefault();
            e.stopPropagation();
            onTap?.(0.5, 0.5);
          }
        }}
        tabIndex={armed ? 0 : undefined}
        onPointerDown={(e) => {
          swiped.current = false;
          if (!armed || !onSwipe || e.button !== 0 || !e.isPrimary) return;
          e.currentTarget.setPointerCapture(e.pointerId);
          drag.current = {
            id: e.pointerId,
            from: point(e.currentTarget, e.clientX, e.clientY),
            x: e.clientX,
            y: e.clientY,
          };
        }}
        onPointerCancel={() => {
          drag.current = null;
        }}
        onPointerUp={(e) => {
          const d = drag.current;
          drag.current = null;
          if (!armed || !d || d.id !== e.pointerId || !onSwipe) return;
          if (Math.hypot(e.clientX - d.x, e.clientY - d.y) > 6) {
            swiped.current = true;
            onSwipe(d.from, point(e.currentTarget, e.clientX, e.clientY));
          }
        }}
        onClick={(e) => {
          if (!armed || swiped.current) return;
          e.stopPropagation();
          onTap?.(...point(e.currentTarget, e.clientX, e.clientY));
        }}
      />
      {!message && overlay && <Bounds image={img.current} json={overlay} />}
      {detail ? fps !== undefined && live && <span id="fps">{fps} fps</span> : <time ref={stamp} />}
    </div>
  );
}
