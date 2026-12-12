// Console disclosure and navigation layout from WHATWG HTML and CSS standards; Playwright uses mocked requests only.
import assert from "node:assert/strict";
import { test } from "node:test";
import { pathToFileURL } from "node:url";
import { webConsolePage } from "../dist/web_console_page.js";

const modulePath = process.env.COOR_PLAYWRIGHT_PATH;

test("console summaries stay inline and keyboard navigation opens sections", { skip: !modulePath }, async () => {
  const { chromium } = await import(pathToFileURL(modulePath).href);
  const browser = await chromium.launch({ headless: true });
  try {
    for (const width of [375, 1024]) {
      for (const colorScheme of ["light", "dark"]) {
        const context = await browser.newContext({ viewport: { width, height: 812 }, colorScheme, hasTouch: true });
        try {
          const page = await context.newPage();
          const errors = [];
          page.on("pageerror", (error) => errors.push(error.message));
          await page.route("https://console.test/**", (route) => {
            const path = new URL(route.request().url()).pathname;
            if (path === "/") return route.fulfill({ contentType: "text/html", body: webConsolePage(true) });
            if (path === "/health")
              return route.fulfill({ json: { version: "0.1.1", commit: "abc1234", deployed_at: null } });
            if (path === "/console/channels") return route.fulfill({ json: { channels: ["example/repo"] } });
            return route.fulfill({
              json: {
                viewer: "web-console-operator",
                agents: [{ agent_id: "one", role: "worker" }],
                leases: [],
                messages: [{ seq: 1, from: "one", to: "all", body: "Hello", ts: Date.now() }],
                last_seq: 1,
              },
            });
          });
          await page.goto("https://console.test/");
          await page.locator("#fleet tr").waitFor();
          assert.equal(await page.locator("#section-messages").getAttribute("open"), null);
          await page.locator('#fleet td[data-label="Role"]').tap();
          assert.match(await page.locator("#role-tip").textContent(), /coding agent/);
          assert.equal(await page.locator("#role-tip").isVisible(), true);
          await page.locator("#role-tip").tap();
          await page.keyboard.press("/");
          assert.equal(await page.locator("#search").evaluate((node) => node === document.activeElement), true);
          assert.equal(await page.locator("#filter-disclosure").getAttribute("open"), "");
          await page.locator("#search").evaluate((node) => node.blur());
          await page.keyboard.press("g");
          await page.keyboard.press("m");
          assert.notEqual(await page.locator("#section-messages").getAttribute("open"), null);
          const summary = page.locator("#messages > details > summary");
          assert.equal(await summary.evaluate((node) => getComputedStyle(node).display), "list-item");
          assert.deepEqual(
            await summary.evaluate((node) => [...node.children].map((child) => getComputedStyle(child).display)),
            ["inline", "inline", "inline"],
          );
          assert.match(await summary.textContent(), /#1.*one → all.*Hello/);
          // Issue #438: the section links are in the sticky top bar; on a phone only the links stay on the screen.
          await page.evaluate(() => window.scrollTo(0, 300));
          const links = await page.locator("#jump-fleet").boundingBox();
          assert.ok(links.y >= 0 && links.y < 20, `the section links stay at the top: ${links.y} px`);
          await page.evaluate(() => window.scrollTo(0, 0));
          await page.locator("#section-fleet > summary").click();
          assert.equal(await page.locator("#section-fleet").getAttribute("open"), null);
          await page.locator("#jump-fleet").click();
          assert.notEqual(await page.locator("#section-fleet").getAttribute("open"), null);
          await page.locator("#template").selectOption("3");
          assert.equal(await page.locator("#body").inputValue(), "Hello from operator: watching the board.");
          assert.equal(
            await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),
            true,
            `${width}px ${colorScheme} layout overflow`,
          );
          assert.deepEqual(errors, []);
        } finally {
          await context.close();
        }
      }
    }
  } finally {
    await browser.close();
  }
});
