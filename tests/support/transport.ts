import { createServer } from "node:http";
import {
  appendFileSync,
  existsSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
import { WebSocketServer } from "ws";
import assert from "node:assert/strict";
const port = Number(process.argv[2]),
  device = process.argv[3];
const event = (name: string) =>
  appendFileSync("events", name + " " + device + "\n");
const path = "/helper/" + device;
let tapped = false;
let taps = 0;
let visible = 0;
const delay = Number(process.env.TEST_AX_DELAY_MS ?? 0);
const connections = new WeakSet();

const server = createServer((req, res) => {
  if (req.url === path + "/ax") {
    assert.equal(req.method, "GET");
    if (!connections.has(req.socket)) {
      event("ax-connect");
      connections.add(req.socket);
    }
    event("ax-http");
    if (existsSync("ax-hold")) {
      writeFileSync("ax-held", "");
      const timer = setInterval(() => {
        if (existsSync("ax-hold")) return;
        clearInterval(timer);
        res.end("[]");
      }, 10);
      return;
    }
    if (existsSync("ax-tree.json")) {
      res.end(readFileSync("ax-tree.json"));
      return;
    }
    if (existsSync("ax-fail")) {
      res.writeHead(503);
      res.end();
      return;
    }
    if (existsSync("ax-close")) res.setHeader("Connection", "close");
    const role = readFileSync("devices/" + device + "/role", "utf8").trim();
    const key = process.env.TEST_BENCH
      ? "count." + visible
      : !tapped
        ? "open"
        : role === "buyer"
          ? "cart"
          : "inventory";
    const frame = process.env.TEST_SCREEN
      ? { x: 0, y: 0, width: 390, height: 844 }
      : { x: 0, y: 0, width: 400, height: 800 };
    const leaf = {
      type: "Button",
      role_description: "button",
      AXUniqueId: role + "." + key,
      AXLabel: null,
      AXValue: null,
      enabled: true,
      frame: { x: 100, y: 350, width: 200, height: 100 },
      children: [],
    };
    const root = {
      type: "Application",
      role_description: "application",
      frame,
      children: process.env.TEST_LOOP
        ? [
            { ...leaf, AXUniqueId: role + ".open" },
            { ...leaf, AXUniqueId: role + ".count." + visible },
          ]
        : [leaf],
    };
    res.setHeader("content-type", "application/json");
    res.end(existsSync("ax-invalid") ? "[{}]" : JSON.stringify([root]));
    return;
  }
  assert.equal(req.url, path + "/stream.mjpeg");
  res.writeHead(200, {
    "Content-Type": "multipart/x-mixed-replace; boundary=frame",
  });
  assert(process.env.TEST_JPEG);
  const before = readFileSync(process.env.TEST_JPEG);
  const after = process.env.TEST_AFTER
    ? readFileSync(process.env.TEST_AFTER)
    : undefined;
  let seq = 0;
  event("stream");
  const timer = setInterval(() => {
    if (existsSync("disconnect")) return res.destroy();
    let data = before;
    if (process.env.TEST_LOOP) {
      const marker = Buffer.alloc(4);
      marker.writeUInt32BE(visible);
      data = Buffer.concat([before.subarray(0, 2), marker, before.subarray(2)]);
    }
    if (after) {
      const jpeg = tapped ? after : before;
      const comment = Buffer.alloc(16);
      comment.writeUInt16BE(0xfffe, 0);
      comment.writeUInt16BE(14, 2);
      comment.writeUInt32BE(++seq, 4);
      comment.writeBigUInt64BE(BigInt(Date.now()), 8);
      data = Buffer.concat([jpeg.subarray(0, 2), comment, jpeg.subarray(2)]);
    }
    res.write(
      "--frame\r\nContent-Type: image/jpeg\r\nContent-Length: " +
        data.length +
        "\r\n\r\n",
    );
    res.write(data);
    res.write("\r\n");
  }, 60);
  res.on("close", () => {
    clearInterval(timer);
    event("stopped");
  });
});
new WebSocketServer({ server, path: path + "/ws" }).on("connection", (ws) => {
  event("socket");
  const send = (tag: number, obj: object) =>
    ws.send(
      Buffer.concat([Buffer.from([tag]), Buffer.from(JSON.stringify(obj))]),
    );
  send(0x82, { width: 390, height: 844, orientation: "portrait" });
  let begin = true;
  ws.on("message", (buf) => {
    assert(Buffer.isBuffer(buf));
    assert.equal(buf[0], 3);
    const { type, x, y, ack } = JSON.parse(buf.subarray(1).toString());
    assert.equal(type, begin ? "begin" : "end");
    assert(Math.abs(x - 0.5) < 0.01 && Math.abs(y - 0.5) < 0.01);
    begin = !begin;
    if (type === "end") {
      tapped = process.env.TEST_AFTER ? !tapped : true;
      const count = ++taps;
      if (delay)
        setTimeout(() => {
          visible = count;
        }, delay);
      else visible = count;
      event("tap");
      writeFileSync("devices/" + device + "/tap", "");
      if (existsSync("drop")) return ws.terminate();
    }
    send(0x84, { ack, ok: !existsSync("reject") });
  });
});
server.listen(port, "127.0.0.1", () =>
  console.log(
    JSON.stringify({
      port,
      device,
      streamUrl: path + "/stream.mjpeg",
      wsUrl: path + "/ws",
    }),
  ),
);
