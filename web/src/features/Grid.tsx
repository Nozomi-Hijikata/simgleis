import { ArrowUpRight, GripVertical, Maximize2 } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import type { Lane } from "@/generated/protocol";
import { gridSize, short } from "@/lib/layout";
import { cleanup, diskSize } from "@/lib/lifecycle";
import { useLayout } from "@/store";
import { Screen } from "./Screen";
import { useGridInput } from "./useGridInput";
export function Grid({
  lanes,
  allowInput,
  move,
  open,
  refresh,
  live,
  rate,
  focus,
  exit,
  marked,
  busy,
  mark,
}: {
  lanes: Lane[];
  allowInput: boolean;
  move: (from: string, index: number) => void;
  open: (lane: Lane) => void;
  refresh: number;
  live: boolean;
  rate: number;
  focus: boolean;
  exit: () => void;
  marked: string[];
  busy: boolean;
  mark: (lease: string) => void;
}) {
  const interactive = allowInput && live && !busy && !focus;
  const input = useGridInput(lanes, marked, interactive, refresh);
  const wall = useRef<HTMLDivElement>(null);
  const manual = useLayout((s) => s.columns);
  const [layout, setLayout] = useState({ columns: 1, height: 500 });
  // biome-ignore lint/correctness/useExhaustiveDependencies: Focus and batch controls change the grid offset without resizing it.
  useLayoutEffect(() => {
    const el = wall.current;
    if (!el) return;
    const measure = () =>
      setLayout(
        gridSize(
          lanes.length,
          el.clientWidth,
          window.innerHeight - el.getBoundingClientRect().top - window.scrollY - 22,
          manual,
        ),
      );
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    window.addEventListener("resize", measure);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, [lanes.length, manual, focus, marked.length, interactive, input.result, input.armed]);
  return (
    <>
      {interactive && (
        <div className="toolbar group-input">
          <Button
            id="gridTap"
            aria-pressed={input.armed}
            disabled={input.sending || input.selected.length > 16}
            onClick={input.toggle}
          >
            {input.armed
              ? "Cancel tap"
              : input.selected.length > 1
                ? `Sync tap (${input.selected.length})`
                : "Grid tap"}
          </Button>
          <span role="status">
            {input.sending
              ? "Sending…"
              : input.selected.length > 16
                ? "Select up to 16 lanes"
                : input.result ||
                  (input.armed &&
                    `Tap ${input.selected.map((l) => l.name).join(", ") || "a device"}`)}
            {input.armed && " · Esc to stop"}
          </span>
        </div>
      )}
      {focus && (
        <Button className="exit" onClick={exit}>
          <Maximize2 /> Exit focus
        </Button>
      )}
      <div
        ref={wall}
        className="wall"
        style={{
          gridTemplateColumns: `repeat(${layout.columns}, minmax(0,1fr))`,
          gridAutoRows: layout.height,
        }}
      >
        {lanes.map((lane, index) => (
          <article
            className="tile"
            key={lane.lease}
            data-selected={marked.includes(lane.lease)}
            onDragOver={(e) => e.preventDefault()}
            onDrop={(e) => {
              e.preventDefault();
              const from = e.dataTransfer.getData("text/plain");
              move(from, index);
            }}
          >
            <div className="tile-head">
              <button
                type="button"
                className="handle"
                aria-label={`Move ${lane.name} to first position`}
                onClick={() => move(lane.name, 0)}
                draggable
                onDragStart={(e) => e.dataTransfer.setData("text/plain", lane.name)}
                title="Drag to reorder or click to move first"
              >
                <GripVertical size={16} />
              </button>
              <input
                aria-label={`Select ${lane.name}`}
                type="checkbox"
                disabled={busy}
                checked={marked.includes(lane.lease)}
                onChange={() => mark(lane.lease)}
              />
              <button
                type="button"
                className="truncate"
                onClick={() => open(lane)}
                title={`${lane.name} · ${lane.owner?.agent ?? "pool"}`}
              >
                <b className="truncate">{lane.name.replace(/-\d+$/, "")}</b>
                <b>{lane.name.match(/-\d+$/)?.[0]}</b>
              </button>
              <i className="dot" />
            </div>
            <button
              className="preview"
              type="button"
              onClick={() => {
                if (!input.armed && !input.sending) open(lane);
              }}
              aria-label={`Open ${lane.name}`}
            >
              <Screen
                armed={input.armed && (!input.selected.length || marked.includes(lane.lease))}
                onTap={(x, y) => input.tap(lane, x, y)}
                lane={lane}
                live={live}
                interval={rate}
                refresh={refresh}
              />
            </button>
            <footer>
              <span className="truncate" title={lane.device}>
                {lane.app ? `${short(lane.app)} · ` : ""}
                {short(lane.device)}
              </span>
              <span title={cleanup(lane)} style={{ whiteSpace: "nowrap" }}>
                {diskSize(lane)}
              </span>
              <ArrowUpRight size={15} />
            </footer>
          </article>
        ))}
      </div>
    </>
  );
}
