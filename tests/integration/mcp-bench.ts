import assert from "node:assert/strict";
import { createInterface } from "node:readline";
import { Readable } from "node:stream";
import { readFileSync, writeFileSync } from "node:fs";
const [exe, mode, n, s, ...names] = process.argv.slice(2);
const lanes = Number(n),
  samples = Number(s);
const native = names.length > 0;
if (native) assert.equal(names.length, lanes);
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
  return {
    id: r.id,
    data: r.result.structuredContent,
    size: Buffer.byteLength(value) + 1,
  };
}
const deadline = setTimeout(
  () => {
    proc.kill();
    throw Error("MCP benchmark stalled");
  },
  Math.max(120000, samples * 10000),
);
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
  if (!native && round === 0) writeFileSync("tools.log", "");
  const start = performance.now();
  const steps =
    mode === "loop"
      ? ["observe", "tap_id"]
      : [mode === "daemon" ? "renew" : mode];
  for (const step of steps) {
    const pending = new Map<number, string>();
    for (let i = 0; i < lanes; i++) {
      const lane = names[i] ?? "bench-" + i;
      const role = i % 2 ? "seller" : "buyer";
      const expected = role + ".count." + (round + 4);
      pending.set(++id, step === "observe" ? role + ".open" : expected);
      send({
        id,
        method: "tools/call",
        params: {
          name: step,
          arguments:
            step === "tap_id"
              ? { lane, id: role + ".open", waitFor: expected }
              : { lane },
        },
      });
    }
    while (pending.size) {
      const r = await receive();
      const target = pending.get(r.id);
      assert(target && pending.delete(r.id));
      if (step === "observe")
        assert(
          r.data.elements.some((e: { id: string }) => e.id === target),
          "missing " + target,
        );
      if (step === "tap_id")
        assert.equal(r.data.changed, true, "no AX change after verified tap");
      if (round >= 0) bytes += r.size;
    }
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
  backend: native ? "simulator" : "mock",
  driver: process.env.SIMGLEIS_TEST_DEVICE ? "test" : "native",
  mockAxDelayMs: process.env.TEST_AX_DELAY_MS
    ? Number(process.env.TEST_AX_DELAY_MS)
    : undefined,
  verifiedTaps: mode === "loop" ? lanes * (samples + 3) : undefined,
  toolProcesses: native
    ? undefined
    : readFileSync("tools.log", "utf8").trim().split("\n").filter(Boolean)
        .length,
  bytesPerCall: bytes / lanes / samples / (mode === "loop" ? 2 : 1),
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
