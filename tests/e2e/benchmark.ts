import assert from "node:assert/strict";
import { unlinkSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { chromium } from "playwright";

const samples = Number(process.env.BENCH_SAMPLES ?? 5);
const seconds = Number(process.env.BENCH_SECONDS ?? 0);
assert(Number.isInteger(samples) && samples >= 1 && samples <= 999);
assert(Number.isInteger(seconds) && seconds >= 0 && seconds <= 86400);
const summary = (values: number[]) => ({
  p50: percentile(values, 0.5),
  p95: percentile(values, 0.95),
  p99: percentile(values, 0.99),
});
const count = Number(process.argv[2]);
const pid = process.env.BENCH_PID!;
function switches() {
  if (process.platform !== "linux") return null;
  try {
    const dir = "/proc/" + pid + "/task";
    return readdirSync(dir).reduce(
      (n, tid) =>
        n +
        Number(
          readFileSync(dir + "/" + tid + "/status", "utf8").match(
            /^voluntary_ctxt_switches:\s*(\d+)/m,
          )?.[1] ?? 0,
        ),
      0,
    );
  } catch {
    return null;
  }
}
const metrics = () => {
  const [cpu, rssKiB] = execFileSync("ps", ["-p", pid, "-o", "%cpu=,rss="], {
    encoding: "utf8",
    env: { ...process.env, LC_ALL: "C" },
  })
    .trim()
    .split(/\s+/)
    .map(Number);
  return { cpu, rssKiB };
};
function percentile(values: number[], p: number) {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.ceil(values.length * p) - 1];
}
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
try {
  const page = await browser.newPage({ viewport: { width: 390, height: 844 } });
  page.setDefaultTimeout(20000);
  await page.setContent("<body style='background:white'></body>");
  await page.screenshot({ path: process.env.TEST_SCREEN });
  await page.screenshot({ path: process.env.TEST_JPEG });
  await page.setContent("<body style='background:black'></body>");
  await page.screenshot({ path: process.env.TEST_AFTER });
  await page.setViewportSize({ width: 2560, height: 1440 });
  let opened = 0,
    frames = 0,
    skipped = 0;
  const age: number[] = [];
  page.on("websocket", (ws) => {
    if (!ws.url().includes("/video/")) return;
    opened++;
    let prev = 0;
    ws.on("framereceived", ({ payload }) => {
      if (typeof payload === "string") return;
      // Test-only JPEG comment contains the frame number and production time.
      const seq = payload.readUInt32BE(6);
      if (prev) skipped += Math.max(0, seq - prev - 1);
      prev = seq;
      age.push(Date.now() - Number(payload.readBigUInt64BE(10)));
      frames++;
    });
  });
  const chrome = await browser.newBrowserCDPSession();
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Performance.enable");
  async function sample() {
    const { processInfo } = await chrome.send("SystemInfo.getProcessInfo");
    const rendererCpuSeconds = processInfo
      .filter((p) => p.type === "renderer")
      .reduce((sum, p) => sum + p.cpuTime, 0);
    const { metrics: values } = await cdp.send("Performance.getMetrics");
    const m = Object.fromEntries(values.map((v) => [v.name, v.value]));
    return {
      elapsedMs: Math.round(performance.now() - start),
      ...metrics(),
      rendererCpuSeconds,
      rendererTaskSeconds: m.TaskDuration,
      heapBytes: m.JSHeapUsedSize,
      frames,
    };
  }
  const start = performance.now();
  await page.goto(readFileSync("server.log", "utf8").trim());
  if (count === 1) {
    await page.waitForSelector("#screen");
    assert.equal(await page.getAttribute("#live", "aria-pressed"), "true");
    await page.click("#grid");
  }
  await page
    .locator(".tile")
    .nth(count - 1)
    .waitFor();
  const startupMs = performance.now() - start;
  const ready = () =>
    page.waitForFunction(
      (count) =>
        Array.from(document.querySelectorAll(".tile time")).filter(
          (t) => t.textContent === "Live",
        ).length === count,
      count,
    );
  await page
    .locator(".tile time")
    .filter({ hasText: "Live" })
    .first()
    .waitFor();
  const firstFrameMs = performance.now() - start;
  await ready();
  const allFramesMs = performance.now() - start;
  const initial = opened;
  const streamStart = await sample();
  const at = performance.now(),
    before = frames;
  await page.waitForTimeout(2000);
  const fps = ((frames - before) * 1000) / (performance.now() - at) / count;
  const streamEnd = await sample();
  const streaming = {
    ...metrics(),
    rendererCpuPercent:
      ((streamEnd.rendererCpuSeconds - streamStart.rendererCpuSeconds) *
        100000) /
      (streamEnd.elapsedMs - streamStart.elapsedMs),
    heapBytes: streamEnd.heapBytes,
  };
  await page.click("#refresh");
  await ready();
  await page.locator(".preview").first().click();
  await page.waitForSelector("#screen");
  await page.click("#grid");
  await ready();
  assert.equal(opened, initial, "Refresh or quick navigation reopened streams");
  const reopens = opened - initial;
  if (count > 1) {
    for (const box of await page.locator(".tile input").all())
      await box.check();
  }
  const trend = [await sample()];
  const end = performance.now() + seconds * 1000;
  while (performance.now() < end) {
    await page.waitForTimeout(Math.min(30000, end - performance.now()));
    await ready();
    const point = await sample();
    assert(point.frames > trend.at(-1)!.frames, "video stalled");
    trend.push(point);
    writeFileSync(
      process.env.BENCH_REPORT + "/trend.json",
      JSON.stringify(trend),
    );
  }
  const acknowledgments: number[] = [],
    changes: number[] = [];
  for (let i = 0; i < samples; i++) {
    if (i === 0) await page.click("#gridTap");
    const tap = performance.now();
    await page.locator(".tile img").first().click();
    const ack = page
      .waitForFunction(
        (n) =>
          (
            document
              .querySelector(".group-input [role=status]")
              ?.textContent?.match(/· Sent/g) || []
          ).length === n,
        count,
      )
      .then(() => performance.now() - tap);
    const paint = page
      .waitForFunction(
        ([n, black]) => {
          const c = document.createElement("canvas").getContext("2d")!;
          const imgs = [
            ...document.querySelectorAll<HTMLImageElement>(".tile img"),
          ];
          return (
            imgs.length === n &&
            imgs.every((img) => {
              if (!img.naturalWidth) return false;
              c.drawImage(img, 0, 0, 1, 1);
              return c.getImageData(0, 0, 1, 1).data[0] < 32 === black;
            })
          );
        },
        [count, i % 2 === 0] as const,
      )
      .then(() => performance.now() - tap);
    const [allAckMs, allChangedMs] = await Promise.all([ack, paint]);
    acknowledgments.push(allAckMs);
    changes.push(allChangedMs);
  }
  writeFileSync("disconnect", "");
  await page.waitForFunction(
    () =>
      ![...document.querySelectorAll(".tile time")].some(
        (t) => t.textContent === "Live",
      ),
  );
  const recoveryStart = performance.now();
  unlinkSync("disconnect");
  await ready();
  const recoveryMs = performance.now() - recoveryStart;
  await page.click("#live");
  await page.selectOption("#rate", "0");
  await page.waitForTimeout(2000);
  const idleStart = switches();
  await page.waitForTimeout(1000);
  const idleEnd = switches();
  const idle = {
    ...metrics(),
    voluntarySwitches:
      idleStart === null || idleEnd === null || idleEnd < idleStart
        ? null
        : idleEnd - idleStart,
  };
  const report = {
    backend: "mock",
    revision: process.env.BENCH_REVISION,
    platform: process.platform,
    devices: count,
    startupMs,
    firstFrameMs,
    allFramesMs,
    fps,
    frames,
    skipped,
    receivedAgeP95Ms: percentile(age, 0.95),
    startupRetries: initial - count,
    reopens,
    samples,
    seconds,
    trend,
    recoveryMs,
    allAckMs: percentile(acknowledgments, 0.5),
    allChangedMs: percentile(changes, 0.5),
    ackMs: summary(acknowledgments),
    changedMs: summary(changes),
    raw: { acknowledgments, changes },
    idle,
    streaming,
  };
  writeFileSync(
    process.env.BENCH_REPORT + "/report.json",
    JSON.stringify(report, null, 2) + "\n",
  );
  console.log(report);
} finally {
  await browser.close();
}
