const $ = (id) => document.getElementById(id);
const token = location.hash.slice(1) || sessionStorage.getItem("consoleToken");
if (location.hash) {
  sessionStorage.setItem("consoleToken", token);
  history.replaceState(null, "", location.pathname);
}
let selected = null,
  busy = false,
  loading = false,
  armed = false,
  repeat = false,
  imageURL = null;
const node = (tag, text, cls = "") => {
  const n = document.createElement(tag);
  n.textContent = text;
  n.className = cls;
  return n;
};
const short = (s) => s.split(".").pop().replaceAll("-", " ");
function note(text, err = false) {
  $("message").textContent = text;
  $("message").classList.toggle("error", err);
}
async function api(body, previousFrame) {
  const r = await fetch("/api", {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      "X-Simgleis": token || "",
      ...(previousFrame ? { "X-Simgleis-Frame": previousFrame } : {}),
    },
    body: JSON.stringify(body),
  });
  if (!r.ok)
    throw Error(
      r.status === 403
        ? "Open the full URL printed by simgleis dashboard."
        : await r.text(),
    );
  if (body.op !== "screen") return r.json();
  if (r.status === 204) return null;
  return { blob: await r.blob(), tag: r.headers.get("X-Simgleis-Frame") };
}
function navigationLocked() {
  return busy === "tap" || busy === "inspect";
}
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
let stopVideo = null,
  resumeVideo = null;
function resumeLive() {
  if (document.hidden || busy || !resumeVideo) return;
  const lease = resumeVideo;
  resumeVideo = null;
  if (!grid && selected?.controllable && selected.lease === lease) startLive();
}
function stopLive() {
  stopVideo?.();
  stopVideo = null;
  $("fps").hidden = true;
  $("live").setAttribute("aria-pressed", "false");
  $("live").classList.remove("active");
}
function startLive() {
  clearScreen();
  $("empty").textContent = "Connecting…";
  note("Opening live video…");
  $("live").setAttribute("aria-pressed", "true");
  $("live").classList.add("active");
  stopVideo = subscribe(
    selected,
    (_, url, fps) => {
      if (fps !== undefined) {
        $("fps").textContent = fps + " fps";
        $("fps").hidden = false;
      }
      $("screen").src = url;
      if (imageURL) URL.revokeObjectURL(imageURL);
      imageURL = url;
      if ($("screen").hidden) {
        $("screen").hidden = false;
        $("empty").hidden = true;
        note("Live video connected.");
        controls();
      }
    },
    (retry) => {
      armed = repeat = false;
      $("fps").hidden = true;
      $("screen").hidden = true;
      $("screen").removeAttribute("src");
      if (imageURL) URL.revokeObjectURL(imageURL);
      imageURL = null;
      $("empty").hidden = false;
      if (retry) {
        $("empty").textContent = "Reconnecting…";
        note("Video interrupted. Tap mode off.", true);
        controls();
        return;
      }
      stopLive();
      $("empty").textContent =
        "Live video unavailable. Use Capture or retry Live.";
      note("Live disconnected. Verify the screen before tapping.", true);
      controls();
    },
  );
  controls();
}
$("live").onclick = () => {
  if (stopVideo) {
    clearScreen();
    action("screen");
  } else startLive();
};

function controls() {
  $("live").disabled = Boolean(busy) || !selected?.controllable;
  for (const id of ["snap", "inspect", "tap"])
    $(id).disabled =
      Boolean(busy) ||
      !selected?.controllable ||
      (id === "tap" && $("screen").hidden);
  $("previous").disabled = $("next").disabled =
    navigationLocked() || visibleLanes().length < 2;
  $("back").disabled = navigationLocked();
  if (stopVideo) $("snap").disabled = true;
  $("follow").disabled = stopVideo || busy || !selected?.controllable;
  $("detail").disabled = grid && !visibleLanes().length;
  $("repeat").hidden = !stopVideo;
  $("repeat").disabled = $("tap").disabled;
  $("repeat").setAttribute("aria-pressed", String(repeat));
  $("repeat").classList.toggle("active", repeat);
  $("follow").hidden = $("snap").hidden = Boolean(stopVideo);
  $("tap").setAttribute("aria-pressed", String(armed && !repeat));
  $("tap").classList.toggle("active", armed && !repeat);
  $("screen").classList.toggle("enabled", armed && !busy);
}
let revision = 0;
function clearScreen() {
  resumeVideo = null;
  stopLive();
  if (busy === "screen") busy = false;
  revision++;
  $("feedback").hidden = true;
  setFollow(false);
  $("timing").hidden = true;
  detailTag = null;
  if (imageURL) URL.revokeObjectURL(imageURL);
  imageURL = null;
  repeat = armed = false;
  $("screen").hidden = true;
  $("screen").removeAttribute("src");
  $("empty").hidden = false;
  $("tree").hidden = true;
  $("tree").textContent = "";
}
function select(lane) {
  const keepLive = Boolean(stopVideo) || (!selected && liveGrid());
  const changed =
    selected?.lease !== lane?.lease ||
    selected?.controllable !== lane?.controllable;
  selected = lane;
  $("current").textContent = $("current").title = lane?.name || "No device";
  if (changed || !lane) clearScreen();
  for (const el of $("lanes").children)
    el.setAttribute("aria-pressed", String(el.dataset.id === lane?.lease));
  const details = $("details");
  details.replaceChildren();
  if (lane) {
    for (const [key, val] of Object.entries({
      Lane: lane.name,
      Device: short(lane.device),
      Runtime: short(lane.runtime),
      Agent: lane.owner?.agent,
      Worktree: lane.owner?.worktree,
      UDID: lane.udid,
      Expires: lane.owner
        ? new Date(lane.expires * 1000).toLocaleString()
        : null,
    })) {
      if (val) details.append(node("dt", key), node("dd", val));
    }
  }
  controls();
  if (!lane) {
    $("empty").textContent = "No managed devices yet.";
    note("Start a lane from a worktree to begin.");
    return;
  }
  if (!lane.controllable) {
    $("empty").textContent =
      lane.state === "ready"
        ? "Private lane. The owner can run up --share."
        : "This lane is " + lane.state + ".";
    note("Screen and input are unavailable.");
    return;
  }
  if (changed) {
    if (keepLive) return startLive();
    $("empty").textContent = "Capturing screen…";
    action("screen");
  }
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
let detailTag = null,
  following = false,
  sampling = false,
  followAfter = 0;
function setFollow(enabled) {
  following = enabled;
  $("follow").setAttribute("aria-pressed", String(enabled));
  $("follow").classList.toggle("active", enabled);
  $("follow").textContent = enabled ? "Following" : "Follow";
}
$("follow").onclick = () => {
  if (following) revision++;
  setFollow(!following);
};
async function sample() {
  if (
    !following ||
    sampling ||
    busy ||
    armed ||
    grid ||
    document.hidden ||
    !selected?.controllable ||
    performance.now() < followAfter
  )
    return;
  sampling = true;
  const version = revision;
  try {
    await captureDetail(selected.name, selected.lease, version);
    if (version === revision)
      note("Following · Checked at " + new Date().toLocaleTimeString());
  } catch {
    if (version === revision) {
      clearScreen();
      controls();
      note("Follow stopped. Capture again to verify the device.", true);
    }
  } finally {
    sampling = false;
  }
}
setInterval(sample, 1000);
async function captureDetail(name, lease, version) {
  const frameData = await api({ op: "screen", name, lease }, detailTag);
  if (!frameData) return;
  const { blob, tag } = frameData;
  if (version !== revision) return;
  const url = URL.createObjectURL(blob);
  try {
    const frame = new Image();
    frame.src = url;
    await frame.decode();
    if (version !== revision || grid || selected?.lease !== lease) return;
    $("screen").src = url;
    if (imageURL) URL.revokeObjectURL(imageURL);
    imageURL = url;
    detailTag = tag;
    $("screen").hidden = false;
    $("empty").hidden = true;
  } finally {
    if (imageURL !== url) URL.revokeObjectURL(url);
  }
}
async function action(op, extra = {}) {
  if (busy || !selected?.controllable || (stopVideo && op === "screen")) return;
  busy = op;
  const version = ++revision;
  let sent = false;
  let dispatchMs = 0;
  controls();
  const { name, lease } = selected;
  try {
    if (op === "inspect") {
      note("Reading accessibility tree…");
      const result = await api({ op, name, lease });
      $("tree").textContent = JSON.stringify(result, null, 2);
      $("tree").hidden = false;
      note("Accessibility tree updated.");
    } else {
      if (op === "tap") {
        armed = repeat;
        note("Sending one tap…");
        $("tree").hidden = true;
        $("timing").hidden = true;
        const dispatchStart = performance.now();
        const live = Boolean(stopVideo);
        await api({ op, name, lease, ...extra, raw: live });
        dispatchMs = Math.round(performance.now() - dispatchStart);
        sent = true;
        if (live) {
          $("timing").textContent = "Last tap · Dispatch " + dispatchMs + " ms";
          $("timing").hidden = false;
          note(
            repeat
              ? "Tap sent. Repeat taps active · Esc to stop."
              : "Tap sent. Verify the result.",
          );
          return;
        }
        note("Tap sent. Updating screen…");
      }
      const start = performance.now();
      await captureDetail(name, lease, version);
      if (version !== revision) return;
      const captureMs = performance.now() - start;
      if (sent) {
        $("timing").textContent =
          "Last tap · Dispatch " +
          dispatchMs +
          " ms · First capture " +
          Math.round(captureMs) +
          " ms";
        $("timing").hidden = false;
      }
      // Let the next interaction proceed immediately. A second still
      // catches animations that started after the first capture.
      if (sent && captureMs < 450) {
        setTimeout(async () => {
          if (version !== revision || document.hidden) return;
          try {
            await captureDetail(name, lease, version);
            if (version === revision)
              note(
                "Tap sent. Verify the result. Captured at " +
                  new Date().toLocaleTimeString(),
              );
          } catch {
            if (version === revision)
              note(
                "Tap sent. Follow-up capture failed. Use Capture to verify.",
                true,
              );
          }
        }, 450 - captureMs);
      }
      note(
        (op === "tap" ? "Tap sent. Verify the result. " : "") +
          "Captured at " +
          new Date().toLocaleTimeString(),
      );
    }
  } catch (e) {
    if (version !== revision) return;
    armed = repeat = false;
    note(
      sent
        ? "Tap sent. Capture failed. Verify before tapping again."
        : e.message,
      true,
    );
    $("empty").textContent = "Capture unavailable. Try Capture again.";
  } finally {
    if (version === revision) {
      $("feedback").hidden = true;
      followAfter = performance.now() + 750;
      busy = false;
      controls();
      resumeLive();
    }
  }
}
$("repeat").onclick = () => {
  revision++;
  armed = repeat = !repeat;
  controls();
  note(repeat ? "Each click sends one tap · Esc to stop." : "Tap mode off.");
};
$("tap").onclick = () => {
  revision++;
  armed = repeat || !armed;
  repeat = false;
  controls();
  note(armed ? "Click the screen to send a single tap." : "Tap mode off.");
};
$("screen").onclick = (e) => {
  if (!armed || busy) return;
  const r = e.currentTarget.getBoundingClientRect();
  const stage = $("stage").getBoundingClientRect();
  $("feedback").style.left = e.clientX - stage.left + "px";
  $("feedback").style.top = e.clientY - stage.top + "px";
  $("feedback").hidden = false;
  action("tap", {
    x: (e.clientX - r.left) / r.width,
    y: (e.clientY - r.top) / r.height,
  });
};
$("snap").onclick = () => {
  armed = false;
  action("screen");
};
$("inspect").onclick = () => {
  armed = repeat = false;
  action("inspect");
};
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
