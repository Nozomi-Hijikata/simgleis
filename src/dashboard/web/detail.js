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
