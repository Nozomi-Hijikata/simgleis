import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { chromium } from "playwright";
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
try {
  const page = await browser.newPage();
  page.setDefaultTimeout(8000);
  const sockets: string[] = [];
  page.on("websocket", (ws) => sockets.push(new URL(ws.url()).pathname));
  await page.goto(readFileSync("server.log", "utf8").trim());
  await page.getByText("View only", { exact: true }).waitFor();
  await page.keyboard.press("l");
  assert.equal(await page.locator("#live").count(), 0);
  assert.equal(await page.inputValue("#rate"), "3000");
  await page.locator(".tile input").first().check();
  assert.equal(
    await page
      .getByRole("button", { name: /Install|Release|New lane/ })
      .count(),
    0,
  );
  await page.locator(".preview").first().click();
  await page.waitForSelector("#screen");
  await page.keyboard.press("t");
  assert.equal(
    await page.locator("#tap,#repeat,#inspect,#live,aside form").count(),
    0,
  );
  assert.deepEqual(sockets, ["/ws/v1/control"]);
} finally {
  await browser.close();
}
