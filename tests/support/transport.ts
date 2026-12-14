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
const server = createServer((req, res) => {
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
