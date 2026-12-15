import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync, unlinkSync } from "node:fs";
import { chromium } from "playwright";

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
try {
  const page = await browser.newPage({ viewport: { width: 390, height: 844 } });
  async function tapInDetail() {
    // The busy render can last less than one Playwright round trip.
    const probe = await page.evaluateHandle(() => {
      const image = document.querySelector<HTMLImageElement>("#screen")!;
      const tap = document.querySelector<HTMLButtonElement>("#tap")!;
      const read = () => ({
        frame: getComputedStyle(image).boxShadow,
        cursor: getComputedStyle(image).cursor,
        opacity: [
          tap,
          document.querySelector("#grid")!,
          document.querySelector("#inspect")!,
        ].map((button) => getComputedStyle(button).opacity),
        bounds: image.getBoundingClientRect().toJSON(),
      });
      const before = read();
      let pending: typeof before | undefined;
      const observer = new MutationObserver(() => {
        if (tap.disabled) pending = read();
      });
      observer.observe(tap, {
        attributes: true,
        attributeFilter: ["disabled"],
      });
      return () => {
        observer.disconnect();
        return { before, pending, after: read() };
      };
    });
    await page.click("#screen");
    await page.locator("#message").filter({ hasText: "Tap sent" }).waitFor();
    const { before, pending, after } = await probe.evaluate((finish) =>
      finish(),
    );
    await probe.dispose();
    assert.deepEqual({ pending, after }, { pending: before, after: before });
  }
  const errors: string[] = [];
  let subscriptions = 0;
  page.on("websocket", (ws) => {
    if (ws.url().includes("/ws/v1/video/")) subscriptions++;
  });
  page.on("pageerror", (e) => errors.push(e.message));
  page.setDefaultTimeout(8000);
  await page.setContent(
    '<body style="display:grid;place-items:center;font:24px sans-serif">Buyer</body>',
  );
  await page.screenshot({ path: process.env.TEST_SCREEN });
  await page.screenshot({ path: process.env.TEST_JPEG });
  await page.setViewportSize({ width: 1920, height: 1080 });
  await page.goto(readFileSync("server.log", "utf8").trim());
  assert.equal(
    await page.locator('link[rel="icon"]').getAttribute("href"),
    "/favicon.svg",
  );
  const mark = page.locator(".brand img");
  assert.equal(await mark.getAttribute("src"), "/favicon.svg");
  await mark.evaluate((image: HTMLImageElement) => image.decode());
  const selectedColors = () =>
    page.locator("#grid").evaluate(async (button) => {
      await Promise.all(
        button.getAnimations().map((animation) => animation.finished),
      );
      const style = getComputedStyle(button);
      return [style.backgroundColor, style.color];
    });
  const lightColors = await selectedColors();
  for (const file of ["dashboard.js", "dashboard.css"]) {
    const sizes = await page.evaluate((file) => {
      const [entry] = performance.getEntriesByName(
        new URL(file, location.href).href,
      ) as PerformanceResourceTiming[];
      return [entry.encodedBodySize, entry.decodedBodySize];
    }, file);
    assert(
      sizes[0] > 0 && sizes[0] < sizes[1],
      file + " should arrive compressed",
    );
  }
  const images = page.locator(".tile img");
  await images.nth(7).waitFor();
  await page.waitForFunction(
    () =>
      document.querySelectorAll(".tile time").length === 8 &&
      [...document.querySelectorAll(".tile time")].every(
        (t) => t.textContent === "Live",
      ),
  );
  assert.equal(await page.getAttribute("#live", "aria-pressed"), "true");
  assert.equal(await page.locator("#rate").count(), 0);
  await page.click("#live");
  assert.equal(await page.inputValue("#rate"), "3000");
  await page.selectOption("#rate", "0");
  await page.waitForFunction(() =>
    [...document.querySelectorAll(".tile time")].every(
      (t) => t.textContent && t.textContent !== "Live",
    ),
  );
  const original = await images.first().getAttribute("src");
  await Promise.all([
    page.waitForResponse((r) => r.status() === 204),
    page.click("#refresh"),
  ]);
  assert.equal(await images.first().getAttribute("src"), original);
  let headerOffsets: number[] | undefined;
  for (const [width, height] of [
    [2400, 1220],
    [1440, 900],
    [1280, 800],
    [1024, 768],
    [768, 900],
    [375, 812],
    [320, 600],
  ]) {
    await page.setViewportSize({ width, height });
    await page.evaluate(
      () =>
        new Promise((resolve) =>
          requestAnimationFrame(() => requestAnimationFrame(resolve)),
        ),
    );
    assert.equal(await images.count(), 8);
    const offsets = await page.locator(".tile-head").evaluateAll((heads) =>
      heads.map((head) => {
        const bounds = head.getBoundingClientRect();
        const left = (selector: string) =>
          Math.round(
            head.querySelector(selector)!.getBoundingClientRect().left -
              bounds.left,
          );
        return [left('input[type="checkbox"]'), left("button.truncate")];
      }),
    );
    assert.equal(offsets.length, 8);
    headerOffsets ??= offsets[0];
    for (const offset of offsets) {
      assert.deepEqual(
        offset,
        headerOffsets,
        "Lane controls shifted at " + width,
      );
    }
    assert(
      await page.evaluate(
        () =>
          document.documentElement.scrollWidth <= innerWidth &&
          [...document.querySelectorAll(".tile img")].every((img) => {
            const p = img.getBoundingClientRect(),
              t = img.closest(".tile")!.getBoundingClientRect();
            return (
              p.width > 0 &&
              p.left >= t.left &&
              p.right <= t.right &&
              p.top >= t.top &&
              p.bottom <= t.bottom &&
              Math.abs(p.width / p.height - 390 / 844) < 0.01
            );
          }),
      ),
      "Layout overflow at " + width,
    );
  }
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.keyboard.press("Control+k");
  await page.locator("dialog[open] input").fill("switch theme");
  await page
    .locator("dialog button")
    .filter({ hasText: "Switch theme" })
    .click();
  assert.equal(await page.getAttribute("html", "data-theme"), "dark");
  assert.notDeepEqual(await selectedColors(), lightColors);
  await page.keyboard.press("Control+k");
  await page.keyboard.press("Escape");
  await page.locator(".tile input").first().check();
  await page.locator(".tile input").nth(1).check();
  await page.getByRole("button", { name: "Release", exact: true }).click();
  assert.match(
    await page.locator("dialog").innerText(),
    /buyer-demo-8ce0b6-0, buyer-demo-8ce0b6-1/,
  );
  await page.getByRole("button", { name: "Cancel" }).click();
  await page.getByRole("button", { name: "2 selected" }).click();
  await page.selectOption("#columns", "4");
  await page.click("#focusGrid");
  assert(await page.isHidden("header"));
  assert((await page.locator(".tile").first().boundingBox())!.width > 240);
  await page.keyboard.press("Escape");
  assert(await page.isVisible("header"));
  await page.keyboard.press("/");
  assert(await page.isVisible("#search:focus"));
  await page.locator(".tile input").last().check();
  await page.focus("#search");
  await page.fill("#search", "buyer");
  assert.equal(await page.locator(".tile").count(), 4);
  await page.keyboard.press("Enter");
  await page.waitForSelector("#screen");
  const draft = page.getByLabel("Keyboard input");
  await draft.fill("入力");
  assert(await page.getByLabel("Send text").isDisabled());
  assert.match(await page.getByRole("alert").innerText(), /printable ASCII/);
  await draft.fill("");
  await page.click("#tap");
  await Promise.all([
    page.waitForRequest(
      (r) => r.method() === "POST" && r.postDataJSON().op === "screen",
    ),
    page.click("#refresh"),
  ]);
  await page.waitForSelector('#tap[aria-pressed="false"]');
  assert.equal(await page.getAttribute("#tap", "aria-pressed"), "false");
  await page.click("#follow");
  await page.locator("#message").filter({ hasText: "Following" }).waitFor();
  await page.keyboard.press("t");
  await page.keyboard.press("ArrowRight");
  assert.equal(await page.getAttribute("#follow", "aria-pressed"), "false");
  assert.equal(await page.textContent("#current"), "buyer-demo-8ce0b6-1");
  assert.equal(await page.getAttribute("#tap", "aria-pressed"), "false");
  await page.setViewportSize({ width: 375, height: 812 });
  assert(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  );
  await page.click("#tap");
  await tapInDetail();
  await page.waitForSelector("#timing");
  assert.match(
    (await page.textContent("#timing")) ?? "",
    /Dispatch [0-9]+ ms · First capture [0-9]+ ms/,
  );
  await page.click("#inspect");
  await page.locator("#tree").filter({ hasText: "buyer.cart" }).waitFor();
  await page.locator(".bounds rect").first().waitFor();
  await page.getByRole("button", { name: "Resources" }).click();
  await page.locator("#message").filter({ hasText: "MiB RSS" }).waitFor();
  const [png] = await Promise.all([
    page.waitForEvent("download"),
    page.getByRole("button", { name: "Save PNG" }).click(),
  ]);
  assert(png.suggestedFilename().endsWith(".png"));
  await page.locator("#inspect").focus();
  // Hold the first capture after switching so Escape always runs while it is pending.
  const pending = Promise.withResolvers<void>();
  const capturing = Promise.withResolvers<void>();
  await page.route("**/api/v1", async (route) => {
    if (route.request().postDataJSON().op === "screen") {
      capturing.resolve();
      await pending.promise;
    }
    await route.continue();
  });
  await page.keyboard.press("ArrowLeft");
  await Promise.race([
    capturing.promise,
    new Promise((_, reject) =>
      setTimeout(() => reject(Error("No capture started")), 5000).unref(),
    ),
  ]);
  assert(await page.isHidden("#timing"));
  await page.keyboard.press("Escape");
  assert.equal(await page.locator(".tile").count(), 4);
  pending.resolve();
  await page.locator(".tile img").first().waitFor();
  assert(await page.isHidden("#screen"));
  await page.setViewportSize({ width: 1920, height: 1080 });
  await page.fill("#search", "");
  assert.equal(await page.locator(".tile input:checked").count(), 0);
  await page.keyboard.press("Escape");
  await page.keyboard.press("l");
  assert.equal(await page.getAttribute("#live", "aria-pressed"), "true");
  await page.keyboard.press("l");
  assert.equal(await page.inputValue("#rate"), "0");
  await page.click("#live");
  await page.waitForFunction(
    () =>
      document.querySelectorAll(".tile time").length === 8 &&
      [...document.querySelectorAll(".tile time")].every(
        (t) => t.textContent === "Live",
      ),
  );
  const beforeRefresh = subscriptions;
  await page.click("#refresh");
  await page.locator(".tile").first().click();
  await page.waitForSelector("#screen");
  await page.click("#grid");
  await images.nth(7).waitFor();
  assert.equal(subscriptions, beforeRefresh);
  const first = await images.first().getAttribute("src");
  await page.waitForFunction(
    (src) => document.querySelector<HTMLImageElement>(".tile img")?.src !== src,
    first,
  );
  await page.locator(".tile").nth(1).click();
  await page.waitForSelector("#screen");
  assert.equal(await page.getAttribute("#live", "aria-pressed"), "true");
  await page.click("#tap");
  await tapInDetail();
  assert.match(
    (await page.textContent("#timing")) ?? "",
    /Dispatch [0-9]+ ms$/,
  );
  assert.equal(await page.getAttribute("#tap", "aria-pressed"), "true");
  const zoom = page.getByRole("slider", { name: /Zoom/ });
  await zoom.focus();
  await page.keyboard.press("End");
  const viewport = page.locator(".viewport");
  const offset = () => viewport.evaluate((el) => [el.scrollLeft, el.scrollTop]);
  const beforePan = await offset();
  assert(beforePan.every((n) => n > 0));
  const pane = (await viewport.boundingBox())!;
  const pan = async () => {
    const x = pane.x + pane.width / 2,
      y = pane.y + pane.height / 2;
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x + 40, y + 50, { steps: 4 });
    await page.mouse.up();
  };
  await page.keyboard.down("Shift");
  await pan();
  await page.keyboard.up("Shift");
  const afterPan = await offset();
  assert(afterPan.every((n, i) => n < beforePan[i]));
  await page.click("#tap");
  await pan();
  assert((await offset()).every((n, i) => n < afterPan[i]));
  await page.getByRole("button", { name: "Fit", exact: true }).click();
  assert.deepEqual(await offset(), [0, 0]);
  await page.click("#tap");
  const box = (await page.locator("#screen").boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height * 0.7);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height * 0.3);
  await page.mouse.up();
  await page.locator("#message").filter({ hasText: "Input sent" }).waitFor();
  await page.waitForSelector("#fps");
  assert.match((await page.textContent("#fps")) ?? "", /^\d+ fps$/);
  if (await page.getByRole("button", { name: "Record", exact: true }).count()) {
    // A timeslice is a minimum. Loaded browsers can deliver the first
    // chunk much later. Observe the native recorder without replacing it.
    await page.evaluate(() => {
      const start = MediaRecorder.prototype.start;
      MediaRecorder.prototype.start = function (
        this: MediaRecorder,
        timeslice?: number,
      ) {
        MediaRecorder.prototype.start = start;
        this.addEventListener("dataavailable", (event) => {
          if (event.data.size)
            document.documentElement.dataset.recorded = "true";
        });
        start.call(this, timeslice);
      };
    });
    await page.getByRole("button", { name: "Record", exact: true }).click();
    await page.waitForFunction(
      () => document.documentElement.dataset.recorded === "true",
    );
    const [clip] = await Promise.all([
      page.waitForEvent("download"),
      page.getByRole("button", { name: "Stop recording" }).click(),
    ]);
    assert.match(clip.suggestedFilename(), /\.(webm|mp4)$/);
    assert(readFileSync(await clip.path()).length > 0);
  }
  page.once("dialog", (d) => d.accept());
  await page.getByRole("button", { name: "Replay" }).first().click();
  await page.waitForFunction(
    () =>
      Array.from(document.querySelectorAll("aside .toolbar")).filter((el) =>
        el.textContent?.includes("swipe ·"),
      ).length === 2,
  );
  assert.equal(await page.locator("#repeat").count(), 0);
  assert.equal(await page.getAttribute("#tap", "aria-pressed"), "true");
  for (let i = 0; i < 2; i++) await tapInDetail();
  await page.keyboard.press("Escape");
  assert.equal(await page.getAttribute("#tap", "aria-pressed"), "false");
  assert(await page.isVisible("#screen"));
  await page.click("#tap");
  writeFileSync("disconnect", "");
  await page.locator("#empty").filter({ hasText: "Reconnecting" }).waitFor();
  unlinkSync("disconnect");
  await page.waitForSelector("#screen");
  assert.equal(await page.getAttribute("#tap", "aria-pressed"), "false");
  await page.click("#screen");
  await page.click("#tap");
  await page.keyboard.press("ArrowRight");
  await page.waitForSelector("#screen");
  assert.equal(await page.getAttribute("#tap", "aria-pressed"), "false");
  await page.keyboard.press("l");
  await page.waitForSelector("#screen");
  assert.equal(await page.getAttribute("#live", "aria-pressed"), "false");
  await page.click("#grid");
  assert.equal(await page.inputValue("#rate"), "0");
  await page.click("#live");
  await images.nth(7).waitFor();
  for (const i of [0, 1]) await page.locator(".tile input").nth(i).check();
  await page.click("#gridTap");
  await images.first().click();
  await page
    .locator(".group-input [role=status]")
    .filter({
      hasText: /buyer-demo-8ce0b6-0 · Sent.*buyer-demo-8ce0b6-1 · Sent/,
    })
    .waitFor();
  assert.equal(await page.getAttribute("#gridTap", "aria-pressed"), "true");
  await page.keyboard.press("Escape");
  assert.equal(await page.getAttribute("#gridTap", "aria-pressed"), "false");
  // Expiration keeps each slot reserved until the user confirms cleanup.
  const expire = (lane: string) =>
    execFileSync(process.argv[2], ["up", "--lane", lane, "--ttl", "1"]);
  expire("seller-demo-8ce0b6-6");
  expire("seller-demo-8ce0b6-7");
  await page.locator(".tile footer").first().getByText("2.0 GiB").waitFor();
  const review = page.getByRole("button", { name: /2 expired/ });
  await review.click();
  const dialog = page.getByRole("dialog");
  await dialog.getByText(/seller-demo-8ce0b6-6/).waitFor();
  assert.equal(await dialog.getByText(/Delete after/).count(), 2);
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await review.click();
  await dialog.getByRole("button", { name: "Delete 2 expired" }).click();
  await page.getByText("6 / 8", { exact: true }).waitFor();
  assert.equal(await review.count(), 0);
  assert.deepEqual(errors, []);
} finally {
  await browser.close();
}
