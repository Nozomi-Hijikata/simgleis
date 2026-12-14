import { type PointerEvent, type RefObject, useLayoutEffect, useRef } from "react";

export function usePan(stage: RefObject<HTMLDivElement | null>, zoom: number, armed: boolean) {
  const previous = useRef(zoom);
  const drag = useRef<{ id: number; x: number; y: number } | null>(null);
  useLayoutEffect(() => {
    const el = stage.current;
    if (!el) return;
    const ratio = zoom / previous.current;
    previous.current = zoom;
    el.scrollLeft = (el.scrollLeft + el.clientWidth / 2) * ratio - el.clientWidth / 2;
    el.scrollTop = (el.scrollTop + el.clientHeight / 2) * ratio - el.clientHeight / 2;
  }, [stage, zoom]);

  function end(e: PointerEvent<HTMLDivElement>) {
    if (drag.current?.id !== e.pointerId) return;
    drag.current = null;
    delete e.currentTarget.dataset.panning;
    e.stopPropagation();
  }

  return {
    "data-zoomed": zoom > 100,
    onPointerDownCapture(e: PointerEvent<HTMLDivElement>) {
      if (zoom === 100 || !e.isPrimary || e.button !== 0) return;
      if (armed && !e.shiftKey && e.target instanceof HTMLImageElement) return;
      // Capture on the viewport so a pan never starts a device swipe or click.
      e.stopPropagation();
      e.preventDefault();
      const el = e.currentTarget;
      el.setPointerCapture(e.pointerId);
      el.dataset.panning = "true";
      drag.current = { id: e.pointerId, x: e.clientX + el.scrollLeft, y: e.clientY + el.scrollTop };
    },
    onPointerMove(e: PointerEvent<HTMLDivElement>) {
      const origin = drag.current;
      if (origin?.id !== e.pointerId) return;
      e.currentTarget.scrollLeft = origin.x - e.clientX;
      e.currentTarget.scrollTop = origin.y - e.clientY;
    },
    onPointerUpCapture: end,
    onPointerCancel: end,
    onLostPointerCapture: end,
  };
}
