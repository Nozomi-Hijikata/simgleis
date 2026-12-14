import assert from "node:assert/strict";
import { createInterface } from "node:readline";
import { Readable } from "node:stream";
import { readFileSync, writeFileSync } from "node:fs";
const [exe, mode, n, s] = process.argv.slice(2);
const lanes = Number(n),
  samples = Number(s);
const proc = Bun.spawn([exe, "mcp"], {
  stdin: "pipe",
  stdout: "pipe",
  stderr: "inherit",
});
const lines = createInterface({
  input: Readable.fromWeb(
    proc.stdout as unknown as Parameters<typeof Readable.fromWeb>[0],
  ),
})[Symbol.asyncIterator]();
let id = 0;
const send = (body: object) =>
  proc.stdin.write(JSON.stringify({ jsonrpc: "2.0", ...body }) + "\n");
async function receive() {
  const { value, done } = await lines.next();
  assert(!done, "unexpected EOF");
  const r = JSON.parse(value);
  assert(!r.error && !r.result.isError, value);
  return { id: r.id, size: Buffer.byteLength(value) + 1 };
}
const deadline = setTimeout(() => {
  proc.kill();
  throw Error("MCP benchmark stalled");
}, 120000);
send({
  id: ++id,
  method: "initialize",
  params: {
    protocolVersion: "2025-11-25",
    capabilities: {},
    clientInfo: { name: "bench", version: "1" },
  },
});
await receive();
send({ method: "notifications/initialized" });
const rounds: number[] = [];
let bytes = 0;
for (let round = -3; round < samples; round++) {
  if (round === 0) writeFileSync("tools.log", "");
  const pending = new Set<number>();
  const start = performance.now();
  for (let i = 0; i < lanes; i++) {
    pending.add(++id);
    send({
      id,
      method: "tools/call",
      params: {
        name: mode === "daemon" ? "renew" : mode,
        arguments: { lane: "bench-" + i },
      },
    });
  }
  while (pending.size) {
    const r = await receive();
    assert(pending.delete(r.id));
    if (round >= 0) bytes += r.size;
  }
  if (round >= 0) rounds.push(performance.now() - start);
}
proc.stdin.end();
assert.equal(await proc.exited, 0);
clearTimeout(deadline);
const sorted = [...rounds].sort((a, b) => a - b);
const percentile = (q: number) => sorted[Math.ceil(q * samples) - 1];
const usage = proc.resourceUsage();
const report = {
  revision: process.env.BENCH_REVISION,
  platform: process.platform,
  mode,
  lanes,
  samples,
  execution: process.env.SIMGLEIS_DAEMON === "1" ? "daemon" : "direct",
  toolProcesses: readFileSync("tools.log", "utf8")
    .trim()
    .split("\n")
    .filter(Boolean).length,
  bytesPerCall: bytes / lanes / samples,
  p50: percentile(0.5),
  p95: percentile(0.95),
  p99: percentile(0.99),
  cpuMicros: Number(usage?.cpuTime.total),
  maxRSS: Number(usage?.maxRSS),
  rounds,
};
writeFileSync(
  process.env.BENCH_REPORT + "/report.json",
  JSON.stringify(report, null, 2) + "\n",
);
console.log({ ...report, rounds: undefined });
