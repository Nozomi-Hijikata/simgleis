"""Optional browser regression suite. Pass the built simgleis binary as the last argument."""
import os
import subprocess
from playwright.sync_api import expect, sync_playwright
from contract import BIN, Contract


def exercise(t, page):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.set_default_timeout(8000)
    page.set_viewport_size({"width": 390, "height": 844})
    page.set_content('<body style="display:grid;place-items:center;font:24px sans-serif">Buyer</body>')
    png = t.root / "fixture.png"
    page.screenshot(path=png)
    t.env.update(TEST_SCREEN=str(png), SIMGLEIS_MAX_LANES="8")
    for i in range(8):
        lane = ("buyer" if i < 4 else "seller") + "-demo-8ce0b6-" + str(i)
        t.invoke("up", "--lane", lane)
        t.invoke("launch", "--lane", lane, "app", "--", lane.split("-")[0])
    with subprocess.Popen([BIN, "dashboard"], cwd=t.root, env=t.env,
                          stdout=subprocess.PIPE, text=True) as proc:
        try:
            page.set_viewport_size({"width": 1920, "height": 1080})
            page.goto(proc.stdout.readline().strip())
            expect(page.locator(".tile img")).to_have_count(8)
            page.select_option("#rate", "0")
            original = page.locator(".tile img").first.get_attribute("src")
            with page.expect_response(lambda r: r.status == 204):
                page.click("#refresh")
            assert page.locator(".tile img").first.get_attribute("src") == original
            for width, height in [(2400, 1220), (1440, 900), (1280, 800),
                                  (1024, 768), (768, 900), (375, 812), (320, 600)]:
                page.set_viewport_size({"width": width, "height": height})
                page.evaluate("() => new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))")
                assert page.evaluate("""() => document.documentElement.scrollWidth <= innerWidth &&
                  [...document.querySelectorAll('.tile img')].every(img=>{
                    const p=img.getBoundingClientRect(), t=img.closest('.tile').getBoundingClientRect();
                    return p.width>0 && p.left>=t.left && p.right<=t.right &&
                      p.top>=t.top && p.bottom<=t.bottom && Math.abs(p.width/p.height-390/844)<0.01;
                  })"""), width
            page.set_viewport_size({"width": 1440, "height": 900})
            page.select_option("#columns", "4")
            page.click("#focusGrid")
            expect(page.locator("header")).to_be_hidden()
            assert page.locator(".tile").first.bounding_box()["width"] > 240
            page.keyboard.press("Escape")
            expect(page.locator("header")).to_be_visible()
            page.keyboard.press("/")
            expect(page.locator("#search")).to_be_focused()
            page.fill("#search", "buyer")
            expect(page.locator(".tile")).to_have_count(4)
            page.locator(".tile").first.click()
            expect(page.locator("#screen")).to_be_visible()
            page.click("#follow")
            expect(page.locator("#message")).to_contain_text("Following")
            page.keyboard.press("t")
            page.keyboard.press("ArrowRight")
            expect(page.locator("#follow")).to_have_attribute("aria-pressed", "false")
            expect(page.locator("#current")).to_have_text("buyer-demo-8ce0b6-1")
            expect(page.locator("#tap")).to_have_attribute("aria-pressed", "false")
            page.set_viewport_size({"width": 375, "height": 812})
            assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
            page.click("#tap")
            page.click("#screen")
            expect(page.locator("#message")).to_contain_text("Tap sent")
            page.click("#inspect")
            expect(page.locator("#tree")).to_contain_text("buyer.cart")
            page.keyboard.press("Escape")
            expect(page.locator(".tile")).to_have_count(4)
            assert sum(line.startswith("tap ") for line in t.events()) == 1
            assert not errors, errors
        finally:
            proc.terminate()
            proc.wait(timeout=8)


if __name__ == "__main__":
    case = Contract("test_dashboard")
    case.setUp()
    try:
        with sync_playwright() as p:
            browser = p.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
            exercise(case, browser.new_page())
            browser.close()
        print("Dashboard checks passed")
    finally:
        case.doCleanups()
