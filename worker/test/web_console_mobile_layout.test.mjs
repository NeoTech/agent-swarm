// Phone rendering checks from WHATWG HTML and CSS media queries; Playwright browsers use mocked HTTP only.
import assert from "node:assert/strict";
import { test } from "node:test";
import { pathToFileURL } from "node:url";
import { webConsolePage } from "../dist/web_console_page.js";

const modulePath = process.env.COOR_PLAYWRIGHT_PATH;
const longName = "agent-" + "long-name-".repeat(18);
const now = Date.parse("2026-01-01T12:00:00Z");
const snapshot = {
  agents: [{ agent_id: longName, role: "worker", last_seen: "2026-01-01T11:00:00Z" }],
  leases: [{ key: "file:" + "long-path/".repeat(20), holder: longName, taken_ms: now - 14_400_000 }],
  messages: [{ seq: 1, from: longName, to: "all", body: "Long message ".repeat(80), ts: now }],
  broker_time: now,
  last_seq: 1,
};

test(
  "phone page fits the viewport and permits filters, expansion and sending",
  { skip: !modulePath, timeout: 120_000 },
  async () => {
    const playwright = await import(pathToFileURL(modulePath).href);
    for (const engine of (process.env.COOR_BROWSER_ENGINES || "chromium").split(",")) {
      const browser = await playwright[engine].launch({ headless: true, timeout: 15_000 });
      try {
        for (const width of [375, 412, 1024]) {
          for (const colorScheme of ["light", "dark"]) {
            for (const writable of [false, true]) {
              const context = await browser.newContext({
                viewport: { width, height: 812 },
                colorScheme,
                hasTouch: true,
              });
              try {
                const page = await context.newPage();
                page.setDefaultTimeout(10_000);
                page.setDefaultNavigationTimeout(10_000);
                const errors = [],
                  sent = [];
                page.on("pageerror", (error) => errors.push(error.message));
                page.on("dialog", (dialog) => dialog.accept());
                await page.route("https://console.test/**", (route) => {
                  const url = new URL(route.request().url());
                  if (url.pathname === "/")
                    return route.fulfill({ contentType: "text/html", body: webConsolePage(writable) });
                  if (url.pathname === "/health")
                    return route.fulfill({ json: { version: "0.1.1", commit: "abc1234", deployed_at: null } });
                  if (url.pathname === "/console/channels")
                    return route.fulfill({ json: { channels: ["example/repo"] } });
                  if (url.pathname.endsWith("/messages")) {
                    sent.push(route.request().postDataJSON());
                    return route.fulfill({ json: { seq: 2 } });
                  }
                  return route.fulfill({ json: snapshot });
                });
                await page.goto("https://console.test/");
                await page.locator("#fleet tr").waitFor();
                const fit = async () =>
                  assert.equal(
                    await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),
                    true,
                    `${engine} ${width}px ${colorScheme} layout overflow`,
                  );
                await fit();
                assert.equal(await page.locator("html").getAttribute("data-theme"), "auto");
                assert.equal(
                  await page.locator("html").evaluate((el) => getComputedStyle(el).colorScheme),
                  colorScheme,
                );
                if (width < 700) {
                  assert.equal(await page.locator("#filter-disclosure .filters").isVisible(), false);
                  assert.equal(await page.locator("#fleet tr").evaluate((el) => getComputedStyle(el).display), "block");
                  await page.locator(".filter-disclosure > summary").tap();
                  assert.equal(await page.locator("#filter-disclosure .filters").isVisible(), true);
                  await fit();
                  assert.equal(
                    await page.locator(".role-chips").evaluate((el) => el.scrollWidth > el.clientWidth),
                    true,
                  );
                  await page.locator("#mobile-sort").selectOption("agent:desc");
                  assert.equal(await page.locator("#mobile-sort").inputValue(), "agent:desc");
                  await page.locator("#jump-messages").tap();
                  for (const selector of ["#leases > details", "#messages > details"]) {
                    const details = page.locator(selector).first();
                    assert.equal(await details.getAttribute("open"), null);
                    await details.locator("summary").tap();
                    assert.notEqual(await details.getAttribute("open"), null);
                    await fit();
                  }
                } else {
                  assert.equal(await page.locator("#filter-disclosure .filters").isVisible(), true);
                }
                for (const selector of ["#load", "#theme", "#channel", "#clear-search", "#role-all", "#fleet time"]) {
                  const target = page.locator(selector);
                  if (await target.isVisible()) {
                    const box = await target.boundingBox();
                    assert.ok(
                      box.width >= 44 && box.height >= 44,
                      `${selector} tap target is ${box.width} x ${box.height}`,
                    );
                  }
                }
                if (width < 700) {
                  await page.setViewportSize({ width: 1024, height: 812 });
                  assert.equal(await page.locator("#filter-disclosure .filters").isVisible(), true);
                  await page.setViewportSize({ width, height: 812 });
                  await fit();
                }
                await page.locator("#fleet time").tap();
                assert.match(
                  await page.locator("#status").textContent(),
                  /2026-01-01T11:00:00/,
                  `${width}px ${colorScheme} ${writable ? "full" : "read"} time tap`,
                );
                if (writable) {
                  // Issue #295: the To combobox takes typed text, then a tap on the matching option.
                  await page.locator("#to").tap();
                  await page.locator("#to").fill("al");
                  await page.locator('#to-list [data-value="all"]').tap();
                  assert.equal(await page.locator("#to").inputValue(), "all");
                  await page.locator("#body").fill("Check the board.");
                  await page.locator("#submit").tap();
                  await page.waitForFunction(() =>
                    document.getElementById("sent").textContent.startsWith("Sent to all at "),
                  );
                  assert.equal(sent.length, 1);
                  assert.equal(sent[0].body, "Check the board.");
                } else assert.equal(await page.locator("#send").count(), 0);
                assert.deepEqual(errors, []);
                if (process.env.COOR_SCREENSHOT_DIR)
                  await page.screenshot({
                    path: `${process.env.COOR_SCREENSHOT_DIR}/${engine}-${width}-${colorScheme}-${writable ? "full" : "read"}.png`,
                    fullPage: true,
                  });
              } finally {
                await context.close();
              }
            }
          }
        }
      } finally {
        await browser.close();
      }
    }
  },
);
