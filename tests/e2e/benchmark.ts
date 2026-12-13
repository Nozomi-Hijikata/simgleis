import assert from "node:assert/strict";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { chromium } from "playwright";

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
  const start = performance.now();
  await page.goto(readFileSync("server.log", "utf8").trim());
  if (count === 1) await page.click("#grid");
  await page
    .locator(".tile img")
    .nth(count - 1)
    .waitFor();
  const startupMs = performance.now() - start;
  await page.selectOption("#rate", "0");
  await page.waitForTimeout(500);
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
  const live = performance.now();
  await page.selectOption("#rate", "-1");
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
  const firstFrameMs = performance.now() - live;
  await ready();
  const allFramesMs = performance.now() - live;
  const initial = opened;
  const at = performance.now(),
    before = frames;
  await page.waitForTimeout(2000);
  const fps = ((frames - before) * 1000) / (performance.now() - at) / count;
  const streaming = metrics();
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
  await page.click("#gridTap");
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
    .waitForFunction((n) => {
      const c = document.createElement("canvas").getContext("2d")!;
      const imgs = [
        ...document.querySelectorAll<HTMLImageElement>(".tile img"),
      ];
      return (
        imgs.length === n &&
        imgs.every((img) => {
          if (!img.naturalWidth) return false;
          c.drawImage(img, 0, 0, 1, 1);
          return c.getImageData(0, 0, 1, 1).data[0] < 32;
        })
      );
    }, count)
    .then(() => performance.now() - tap);
  const [allAckMs, allChangedMs] = await Promise.all([ack, paint]);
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
    allAckMs,
    allChangedMs,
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
