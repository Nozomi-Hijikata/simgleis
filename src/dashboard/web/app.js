let gridScroll = 0;
function mode(value, lane) {
  if (navigationLocked()) return;
  if (grid && !value) gridScroll = window.scrollY;
  document.body.classList.remove("focus");
  $("focusGrid").setAttribute("aria-pressed", "false");
  $("focusGrid").textContent = "Focus";
  grid = value;
  $("navigation").hidden = grid;
  chosen = true;
  $("detailPane").hidden = grid;
  for (const id of ["wall", "wallStatus", "rate", "gridTools"])
    $(id).hidden = !grid;
  document.querySelector("main").classList.toggle("grid", grid);
  for (const id of ["grid", "detail"]) {
    const pressed = (id === "grid") === grid;
    $(id).classList.toggle("active", pressed);
    $(id).setAttribute("aria-pressed", String(pressed));
  }
  if (grid) {
    clearScreen();
    syncGrid();
    window.scrollTo(0, gridScroll);
    captureGrid(true);
  } else {
    for (const key of cards.keys()) discard(key);
    const target =
      lane ||
      visibleLanes().find((l) => l.lease === selected?.lease) ||
      visibleLanes()[0] ||
      (!$("search").value && catalog[0]) ||
      null;
    selected = null;
    window.scrollTo(0, 0);
    select(target);
  }
}
async function refresh(force = false) {
  if (loading || busy) return;
  loading = true;
  try {
    const { capacity: c, lanes, viewOnly } = await api({ op: "list" });
    $("live").hidden = $("liveGrid").disabled = $("liveGrid").hidden = viewOnly;
    $("tap").hidden = $("inspect").hidden = viewOnly;
    document.querySelector("header small").textContent = viewOnly
      ? "View only"
      : "Simulator console";
    if (busy) return;
    $("state").textContent = "Connected";
    $("connection").className = "live";
    $("metrics").replaceChildren();
    for (const [label, value] of [
      ["Managed devices", c.managed + " / " + c.maximum],
      ["Batch slots", c.batch],
      ["New slots", c.free],
      ["Available memory", (c.availableMb / 1024).toFixed(1) + " GiB"],
    ]) {
      const m = node("div", label, "metric");
      m.append(node("b", value));
      $("metrics").append(m);
    }
    $("total").textContent = lanes.length + " total";
    const laneScroll = $("lanes").scrollTop;
    $("lanes").replaceChildren();
    for (const lane of lanes) {
      const b = node("button", "", "lane");
      b.dataset.id = lane.lease;
      b.append(
        node("i", "", "dot " + lane.state),
        document.createTextNode(
          lane.state === "idle"
            ? "Warm device " + lane.name.slice(5, 13)
            : lane.name,
        ),
        node("small", lane.state + " · " + (lane.owner?.agent || "pool")),
      );
      b.onclick = () => {
        if (!navigationLocked()) select(lane);
      };
      $("lanes").append(b);
    }
    $("lanes").scrollTop = laneScroll;
    catalog = lanes;
    if (!chosen) mode(lanes.filter((l) => l.controllable).length >= 2);
    else if (grid) {
      syncGrid();
      captureGrid(force);
    } else {
      const before = revision;
      select(
        lanes.find((l) => l.lease === selected?.lease) ||
          visibleLanes()[0] ||
          (!$("search").value ? lanes[0] : null),
      );
      if (force && revision === before && !armed) action("screen");
    }
  } catch (e) {
    if (busy) return;
    $("state").textContent = "Disconnected";
    $("connection").className = "";
    catalog = [];
    for (const key of cards.keys()) discard(key);
    $("wallStatus").textContent = e.message;
    $("lanes").replaceChildren();
    select(null);
    note(e.message, true);
  } finally {
    loading = false;
  }
}
$("grid").onclick = () => mode(true);
$("detail").onclick = () => mode(false);
$("refresh").onclick = () => refresh(true);
let previousRate = $("rate").value;
$("rate").onchange = () => {
  if (!liveGrid()) previousRate = $("rate").value;
  for (const card of cards.values()) {
    card.failed = false;
    card.due = false;
    syncVideo(card);
  }
  nextCapture = 0;
  captureGrid();
};
function step(delta) {
  if (navigationLocked() || grid) return;
  const lanes = visibleLanes();
  if (!lanes.length) return;
  const i = lanes.findIndex((l) => l.lease === selected?.lease);
  select(lanes[i < 0 ? 0 : (i + delta + lanes.length) % lanes.length]);
  const item = $("lanes").querySelector('[aria-pressed="true"]');
  if (item)
    $("lanes").scrollTop +=
      item.getBoundingClientRect().top - $("lanes").getBoundingClientRect().top;
}
$("previous").onclick = () => step(-1);
$("next").onclick = () => step(1);
$("back").onclick = () => mode(true);
$("columns").onchange = fit;
$("search").oninput = () => {
  syncGrid();
};
$("focusGrid").onclick = () => {
  const active = document.body.classList.toggle("focus");
  $("focusGrid").setAttribute("aria-pressed", String(active));
  $("focusGrid").textContent = active ? "Exit focus" : "Focus";
  fit();
};
function disarm() {
  if (!armed) return;
  armed = repeat = false;
  controls();
  if (!busy) note("Tap mode off.");
}
addEventListener("blur", disarm);
addEventListener("keydown", (e) => {
  if (e.key === "Escape" && armed) {
    disarm();
    return;
  }
  if (
    e.altKey ||
    e.ctrlKey ||
    e.metaKey ||
    e.isComposing ||
    e.repeat ||
    navigationLocked()
  )
    return;
  if (e.target.matches("input,select,textarea")) {
    if (e.key === "Escape" && e.target === $("search") && !e.target.value)
      e.target.blur();
    return;
  }
  switch (e.key) {
    case "/":
      if (grid) {
        e.preventDefault();
        $("search").focus();
      }
      break;
    case "f":
      if (grid) $("focusGrid").click();
      break;
    case "l":
      if (grid && !$("liveGrid").disabled) {
        $("rate").value = liveGrid() ? previousRate : "-1";
        $("rate").onchange();
      } else if (!grid && !$("live").hidden) $("live").click();
      break;
    case "T":
      if (!grid && stopVideo && e.shiftKey) $("repeat").click();
      break;
    case "t":
      if (!grid && !$("tap").hidden) $("tap").click();
      break;
    case "r":
      if (!armed) refresh(true);
      break;
    case "ArrowRight":
      if (!grid) {
        e.preventDefault();
        step(1);
      }
      break;
    case "ArrowLeft":
      if (!grid) {
        e.preventDefault();
        step(-1);
      }
      break;
    case "Escape":
      if (!grid) mode(true);
      else if (document.body.classList.contains("focus"))
        $("focusGrid").click();
      break;
  }
});
addEventListener("resize", fit);
document.addEventListener("visibilitychange", () => {
  for (const card of cards.values()) syncVideo(card);
  if (!document.hidden) {
    resumeLive();
    refresh();
    pump();
  } else {
    resumeVideo = stopVideo ? selected.lease : null;
    if (stopVideo) {
      stopLive();
      $("screen").hidden = true;
      $("empty").hidden = false;
      $("empty").textContent = "Video paused";
    }
    disarm();
    controls();
  }
});
refresh();
setInterval(() => {
  if (!document.hidden) refresh();
}, 5000);
setInterval(() => captureGrid(), 500);
