// Embedded with grid, detail and app in one script by dashboard/mod.rs.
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
