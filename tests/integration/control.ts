import assert from "node:assert/strict";
import { once } from "node:events";
import { readFileSync } from "node:fs";
import WebSocket from "ws";

const url = new URL(readFileSync("server.log", "utf8").trim());
const token = url.hash.slice(1);
const readonly = process.argv[2] === "view-only";
const deadline = setTimeout(() => {
  throw Error("Control deadline exceeded");
}, 15000);
const endpoint = new URL("/api/v1", url);
async function api(body: object, status = 200) {
  const response = await fetch(endpoint, {
    method: "POST",
    headers: { "X-Simgleis": token, "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  assert.equal(response.status, status);
  if (status === 200) return response.json();
}
const ws = new WebSocket(`ws://${url.host}/ws/v1/control`, {
  headers: { Origin: url.origin },
});
await once(ws, "open");
const pending = new Map<
  number,
  (value: { result?: unknown; error?: { code: number } }) => void
>();
const updated = Promise.withResolvers<void>();
ws.on("message", (data) => {
  const msg = JSON.parse(data.toString());
  if (msg.method === "lane.updated") {
    updated.resolve();
    return;
  }
  const cb = pending.get(msg.id);
  assert(cb);
  pending.delete(msg.id);
  cb(msg);
});
function request(id: number, method: string, params: object) {
  const response = Promise.withResolvers<{
    result?: unknown;
    error?: { code: number };
  }>();
  pending.set(id, response.resolve);
  ws.send(JSON.stringify({ jsonrpc: "2.0", method, id, params }));
  return response.promise;
}
assert.deepEqual((await request(0, "session.open", { token })).result, {
  viewOnly: readonly,
});
const { lanes } = (await api({ op: "list" })) as {
  lanes: { name: string; lease: string }[];
};
const { name, lease } = lanes.find((l) => l.name === "secondary")!;
const tap = { lane: name, lease, x: 0.5, y: 0.5, raw: true };
if (readonly) {
  assert.equal((await request(1, "input.tap", tap)).error?.code, -32001);
  await api({ op: "create", name: "third" }, 403);
} else {
  assert.equal(
    (await request(1, "input.tap", { ...tap, lease: "retired" })).error?.code,
    -32000,
  );
  const first = request(2, "input.tap", tap);
  const busy = request(3, "input.tap", tap);
  assert.equal((await busy).error?.code, -32002);
  assert((await first).result);
  assert.equal((await request(2, "input.tap", tap)).error?.code, -32600);
  const target = { lane: name, lease };
  assert(
    (
      await request(4, "input.swipe", {
        ...target,
        from: [0.5, 0.7],
        to: [0.5, 0.2],
        raw: true,
      })
    ).result,
  );
  assert(
    (await request(5, "input.type", { ...target, text: "hello test" })).result,
  );
  assert.equal(
    (await request(6, "input.type", { ...target, text: "" })).error?.code,
    -32000,
  );
  await api({ op: "stats", name, lease });
  const trace = await api({ op: "trace", name, lease });
  assert(!JSON.stringify(trace).includes("hello test"));
  await api({ op: "create", name: "third" });
  await api({ op: "create", name: "third" }, 409);
  const latest = (await api({ op: "list" })) as { lanes: typeof lanes };
  const third = latest.lanes.find((l) => l.name === "third")!;
  await api({
    op: "install",
    name: "third",
    lease: third.lease,
    app: process.cwd() + "/Fixture.app",
  });
  await api({ op: "release", name: "third", lease: "retired" }, 409);
  await updated.promise;
  await api({ op: "release", name: "third", lease: third.lease });
}
ws.close();
await once(ws, "close");
clearTimeout(deadline);
