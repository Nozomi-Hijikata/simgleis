import type { Lane } from "@/generated/protocol";
export const short = (id: string) => id.split(".").pop()?.replaceAll("-", " ") ?? id;
export function visible(lanes: Lane[], query: string, order: string[]) {
  const term = query.trim().toLowerCase();
  const ranks = new Map(order.map((name, i) => [name, i]));
  const rank = (l: Lane) => ranks.get(l.name) ?? Infinity;
  return lanes
    .filter(
      (l) =>
        l.controllable &&
        [
          l.name,
          l.app,
          l.owner?.agent,
          l.owner?.worktree,
          l.udid,
          short(l.device),
          short(l.runtime),
        ].some((v) => v?.toLowerCase().includes(term)),
    )
    .sort((a, b) => rank(a) - rank(b));
}
// Apply the move only to matching slots so clearing a filter preserves other lanes.
export function moveLane(all: Lane[], matching: Lane[], from: string, index: number) {
  const names = matching.map((l) => l.name);
  const slots = new Set(names);
  if (!slots.has(from)) return;
  names.splice(names.indexOf(from), 1);
  names.splice(index, 0, from);
  let i = 0;
  return all.map((l) => (slots.has(l.name) ? names[i++] : l.name));
}
export function gridSize(count: number, width: number, height: number, manual: number) {
  const max = Math.min(count, Math.max(1, Math.floor((width + 16) / 166)));
  let columns = max,
    best = 0;
  for (let n = 1; n <= max; n++) {
    const rows = Math.ceil(count / n);
    const w = (width + 16) / n - 16;
    const h = (height + 16) / rows - 16;
    const size = Math.min(w - 32, Math.max(0, h - 100) * 0.463);
    if (size > best || (size === best && rows < Math.ceil(count / columns))) {
      best = size;
      columns = n;
    }
  }
  columns = manual ? Math.max(1, Math.min(max, manual)) : columns;
  return {
    columns,
    height: Math.max(
      300,
      Math.min(930, Math.floor((height + 16) / Math.ceil(Math.max(count, 1) / columns) - 16)),
    ),
  };
}
