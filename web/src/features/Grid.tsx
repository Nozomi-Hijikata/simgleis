import { ArrowUpRight, GripVertical, Maximize2 } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import type { Lane } from "@/generated/protocol";
import { gridSize, short } from "@/lib/layout";
import { useLayout } from "@/store";
import { Screen } from "./Screen";
export function Grid({
  lanes,
  open,
  refresh,
  rate,
  focus,
  exit,
  marked,
  mark,
}: {
  lanes: Lane[];
  open: (lane: Lane) => void;
  refresh: number;
  rate: number;
  focus: boolean;
  exit: () => void;
  marked: string[];
  mark: (lease: string) => void;
}) {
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
  }, [lanes.length, manual, focus, marked.length]);
  return (
    <>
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
        {lanes.map((lane) => (
          <article
            className="tile"
            key={lane.lease}
            data-selected={marked.includes(lane.lease)}
            onDragOver={(e) => e.preventDefault()}
            onDrop={(e) => {
              e.preventDefault();
              const from = e.dataTransfer.getData("text/plain");
              const names = lanes.map((l) => l.name);
              if (!names.includes(from)) return;
              names.splice(names.indexOf(from), 1);
              names.splice(lanes.indexOf(lane), 0, from);
              useLayout.setState({ order: names });
            }}
          >
            <div className="tile-head">
              <button
                type="button"
                className="handle"
                aria-label="Move device to first position"
                onClick={() =>
                  useLayout.setState({
                    order: [
                      lane.name,
                      ...lanes.filter((l) => l.name !== lane.name).map((l) => l.name),
                    ],
                  })
                }
                draggable
                onDragStart={(e) => e.dataTransfer.setData("text/plain", lane.name)}
                title="Drag to reorder"
              >
                <GripVertical size={16} />
              </button>
              <input
                aria-label={`Select ${lane.name}`}
                type="checkbox"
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
              onClick={() => open(lane)}
              aria-label={`Open ${lane.name}`}
            >
              <Screen lane={lane} live={rate === -1} interval={rate} refresh={refresh} />
            </button>
            <footer>
              <span className="truncate" title={lane.device}>
                {short(lane.device)}
              </span>
              <ArrowUpRight size={15} />
            </footer>
          </article>
        ))}
      </div>
    </>
  );
}
