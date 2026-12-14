import assert from "node:assert/strict";
import { once } from "node:events";
import { execFileSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { readFileSync } from "node:fs";
import { setTimeout as delay } from "node:timers/promises";
import WebSocket from "ws";

const [binary, name, mode] = process.argv.slice(2);
const url = new URL(readFileSync("server.log", "utf8").trim());
const token = url.hash.slice(1);
const { lanes }: { lanes: { name: string; lease: string }[] } = JSON.parse(
  execFileSync(binary, ["status"], { encoding: "utf8" }),
);
const lane = lanes.find((l) => l.name === name);
assert(lane, "expected active lane");
const { lease } = lane;
const connect = () =>
  new WebSocket("ws://" + url.host + "/live", {
    headers: { Origin: url.origin },
  });
const deadline = setTimeout(() => {
  throw Error("Live channel timed out");
}, 8000);
if (mode === "view-only") {
  // Bun 1.3's ws client does not expose the rejected upgrade response.
  const response = await fetch(new URL("/live", url), {
    headers: {
      Origin: url.origin,
      Connection: "Upgrade",
      Upgrade: "websocket",
      "Sec-WebSocket-Key": randomBytes(16).toString("base64"),
      "Sec-WebSocket-Version": "13",
    },
  });
  assert.equal(response.status, 403);
} else {
  for (const sub of [
    { name, lease, token: "invalid" },
    { name, lease: "old", token },
  ]) {
    const ws = connect();
    ws.on("message", () =>
      assert.fail("Rejected subscription received a frame"),
    );
    await once(ws, "open");
    ws.send(JSON.stringify(sub));
    await once(ws, "close");
  }
  const ws = connect();
  let frames = 0;
  ws.on("message", () => frames++);
  await once(ws, "open");
  ws.send(JSON.stringify({ name, token, lease }));
  await once(ws, "message");
  const streams = () =>
    readFileSync("events", "utf8")
      .split("\n")
      .filter((line) => line.startsWith("stream ")).length;
  const before = streams();
  if (process.env.SIMGLEIS_DAEMON === "1") {
    execFileSync(binary, ["wait", "--stable", "--lane", name]);
    assert.equal(streams(), before, "AX wait opened a second upstream stream");
  }
  const other = connect();
  await once(other, "open");
  other.send(JSON.stringify({ name, token, lease }));
  await once(other, "message");
  other.send("next");
  await once(other, "message");
  assert.equal(
    streams(),
    before,
    "a second viewer opened another upstream stream",
  );
  other.close();
  await once(other, "close");
  await delay(300);
  assert.equal(frames, 1);
  ws.send("next");
  await once(ws, "message");
  const closed = once(ws, "close");
  execFileSync(binary, ["release", "--lane", name]);
  await closed;
  assert.equal(frames, 2);
}
clearTimeout(deadline);
