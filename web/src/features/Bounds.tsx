import { useLayoutEffect, useState } from "react";

type Frame = { x: number; y: number; width: number; height: number };
export function Bounds({ image, json }: { image: HTMLImageElement | null; json: string }) {
  const [size, setSize] = useState([0, 0]);
  useLayoutEffect(() => {
    if (!image) return;
    const measure = () => setSize([image.clientWidth, image.clientHeight]);
    const observer = new ResizeObserver(measure);
    observer.observe(image);
    measure();
    return () => observer.disconnect();
  }, [image]);
  const data = JSON.parse(json) as { screen?: Frame; elements?: { frame?: Frame; id?: string }[] };
  const w = data.screen?.width,
    h = data.screen?.height;
  if (!w || !h || !Array.isArray(data.elements) || Math.abs(size[0] / size[1] - w / h) > 0.03)
    return null;
  return (
    <svg
      aria-label="Accessibility bounds"
      className="bounds"
      width={size[0]}
      height={size[1]}
      viewBox={`0 0 ${w} ${h}`}
      preserveAspectRatio="none"
    >
      <title>Accessibility bounds</title>
      {data.elements.map(
        ({ frame: f, id }, i) =>
          f && (
            <rect
              key={String(i) + id}
              x={f.x}
              y={f.y}
              width={f.width}
              height={f.height}
              stroke="#00be91"
              strokeWidth="2"
              fill="#00be9118"
            />
          ),
      )}
    </svg>
  );
}
