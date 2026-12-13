const liveGrid = () => $("rate").value === "-1";
function syncVideo(card) {
  if (!grid || !card.visible || document.hidden || !liveGrid()) {
    if (card.stop) card.stamp.textContent = "Paused";
    card.stop?.();
    card.stop = null;
    return;
  }
  if (card.stop || card.failed) return;
  card.stamp.textContent = "Connecting";
  card.stop = subscribe(
    card.lane,
    (image, url) => {
      const previous = card.frame.querySelector("img");
      if (previous) previous.src = url;
      else card.frame.replaceChildren(image);
      if (card.url) URL.revokeObjectURL(card.url);
      card.url = url;
      card.tag = null;
      card.el.classList.remove("stale");
      card.stamp.textContent = "Live";
    },
    (retry) => {
      if (!retry) {
        card.stop = null;
        card.failed = true;
      }
      card.el.classList.add("stale");
      if (card.url) URL.revokeObjectURL(card.url);
      card.url = card.tag = null;
      card.frame.replaceChildren(
        node("span", retry ? "Reconnecting…" : "Use Refresh to retry"),
      );
      card.stamp.textContent = retry ? "Retrying" : "Live unavailable";
    },
    1000 / 12,
  );
}
let grid = false,
  chosen = false,
  catalog = [],
  nextCapture = 0;
const cards = new Map();
function visibleLanes() {
  const q = $("search").value.trim().toLowerCase();
  return catalog.filter(
    (l) =>
      l.controllable &&
      (!q ||
        [
          l.name,
          l.owner?.agent,
          short(l.device),
          short(l.runtime),
          l.udid,
        ].some((v) => v?.toLowerCase().includes(q))),
  );
}
function fit() {
  const wall = $("wall");
  if (!grid || !cards.size) return;
  const width = $("gridTools").clientWidth;
  const gap = parseFloat(getComputedStyle(wall).columnGap);
  const available = Math.max(
    0,
    document.documentElement.clientHeight -
      wall.offsetTop -
      $("wallStatus").offsetHeight -
      2,
  );
  // Pick the layout with the largest complete portrait screen.
  // Keep a readable minimum size and allow vertical scrolling on small displays.
  const limit = Math.min(
    cards.size,
    Math.max(1, Math.floor((width + gap) / (140 + gap))),
  );
  const manual = Math.min(limit, Number($("columns").value));
  let cols = 1,
    height = 0,
    best = -1;
  for (let n = 1; n <= limit; n++) {
    if (manual && n !== manual) continue;
    const rows = Math.ceil(cards.size / n);
    const cell = (width + gap) / n - gap;
    const chrome = cell <= 217 ? 94 : 80;
    const h = manual
      ? Math.min(1080, (cell - 18) * 2.16 + chrome, Math.max(340, available))
      : Math.min(
          1024,
          Math.max(width < 600 ? 320 : 280, (available + gap) / rows - gap),
        );
    const screen = Math.min(cell - 18, (h - chrome) / 2.16);
    const overflow = Math.max(0, rows * (h + gap) - gap - available);
    const score =
      screen / (1 + overflow / Math.max(available, 1)) -
      (rows * n - cards.size);
    if (score > best) {
      best = score;
      cols = n;
      height = Math.min(h, (cell - 18) * 2.25 + chrome);
    }
  }
  wall.style.setProperty("--cols", cols);
  wall.style.setProperty("--height", height + "px");
  wall.style.setProperty("--available", available + "px");
  wall.style.maxWidth = cols * Math.min(520, height * 0.72 + 30) + "px";
}
function discard(key) {
  const card = cards.get(key);
  card.stop?.();
  observer.unobserve(card.el);
  card.el.remove();
  if (card.url) URL.revokeObjectURL(card.url);
  cards.delete(key);
}
function syncGrid() {
  const visible = visibleLanes();
  $("detail").disabled = !visible.length;
  $("count").textContent =
    visible.length + " of " + catalog.length + " devices";
  for (const key of cards.keys())
    if (!visible.some((l) => l.lease === key)) discard(key);
  for (const lane of visible) {
    if (cards.has(lane.lease)) continue;
    const el = node("button", "", "tile");
    el.dataset.lease = lane.lease;
    el.title = lane.name + " · " + lane.owner.agent + " · Open in Detail";
    const label = node("div", "", "label");
    // Keep the distinguishing replica number visible when a name is shortened.
    const name = node("span", "", "name");
    const suffix = lane.name.match(/-\d{1,6}$/)?.[0] || "";
    name.append(
      node("strong", lane.name.slice(0, lane.name.length - suffix.length)),
      suffix,
    );
    label.append(
      node("i", "", "dot ready"),
      name,
      node("small", lane.owner.agent),
    );
    const frame = node("div", "", "preview"),
      placeholder = node("span", "Waiting for capture");
    frame.append(placeholder);
    const footer = node("footer", ""),
      stamp = node("time", "—");
    footer.append(
      node("small", short(lane.device) + " · " + short(lane.runtime)),
      stamp,
    );
    el.append(label, frame, footer);
    el.onclick = () => mode(false, lane);
    cards.set(lane.lease, { el, frame, stamp, lane });
    $("wall").append(el);
    observer.observe(el);
  }
  visible.forEach((lane, index) => {
    const el = cards.get(lane.lease).el;
    if ($("wall").children[index] !== el)
      $("wall").insertBefore(el, $("wall").children[index] || null);
  });
  $("wallStatus").textContent = visible.length
    ? "Select a screen for details · / Filter · F Focus · R Refresh"
    : $("search").value
      ? "No matching devices. Clear the filter to see all lanes."
      : "No accessible screens. Start a lane or share one with simgleis up --share.";
  fit();
}
// Capture visible tiles first. Offscreen lanes cost no simctl invocations.
const observer = new IntersectionObserver((entries) => {
  for (const entry of entries) {
    const card = cards.get(entry.target.dataset.lease);
    if (!card || card.el !== entry.target) continue;
    card.visible = entry.isIntersecting;
    syncVideo(card);
    if (card.visible && !card.pending && (!card.url || Number($("rate").value)))
      card.due = true;
  }
  pump();
});
let running = 0;
async function snapshot(card) {
  const { name, lease } = card.lane;
  card.pending = true;
  running++;
  let url;
  try {
    const frame = await api({ op: "screen", name, lease }, card.tag);
    if (cards.get(lease) !== card || liveGrid()) return;
    if (frame) {
      const img = new Image();
      img.alt = name + " screen";
      url = URL.createObjectURL(frame.blob);
      img.src = url;
      await img.decode();
      if (cards.get(lease) !== card || liveGrid()) return;
      card.frame.replaceChildren(img);
      if (card.url) URL.revokeObjectURL(card.url);
      card.url = url;
      card.tag = frame.tag;
      url = null;
    }
    card.stamp.textContent = new Date().toLocaleTimeString([], {
      hour12: false,
    });
    card.el.classList.remove("stale");
  } catch (e) {
    if (cards.get(lease) !== card || liveGrid()) return;
    card.el.classList.add("stale");
    if (card.url) URL.revokeObjectURL(card.url);
    card.url = null;
    card.tag = null;
    card.frame.replaceChildren(node("span", "Capture unavailable"));
    card.stamp.textContent = "Retry";
  } finally {
    if (url) URL.revokeObjectURL(url);
    running--;
    card.pending = false;
    pump();
  }
}
function pump() {
  if (liveGrid()) return;
  if (!grid || document.hidden) return;
  for (const card of [...cards.values()].sort(
    (a, b) => (a.last || 0) - (b.last || 0),
  )) {
    if (running >= 4) break;
    if (card.visible && card.due && !card.pending) {
      card.due = false;
      card.last = performance.now();
      snapshot(card);
    }
  }
}
function captureGrid(force = false) {
  if (!grid || document.hidden) return;
  if (liveGrid()) {
    for (const card of cards.values()) {
      if (force) card.failed = false;
      syncVideo(card);
    }
    return;
  }
  const interval = Number($("rate").value);
  if (!force && (!interval || Date.now() < nextCapture)) return;
  nextCapture = Date.now() + interval;
  for (const card of cards.values())
    if (!card.pending && (force || card.visible)) card.due = true;
  pump();
}
