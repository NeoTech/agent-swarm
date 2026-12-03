// The tight top section of the web console (issue #262): role help popover, collapsible filters, one Admin help link; WHATWG DOM; Playwright uses mocked requests only.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { pathToFileURL } from "node:url";
import { webConsolePage } from "../dist/web_console_page.js";
import { browser } from "./helpers/web_console_browser.mjs";

const help = JSON.parse(readFileSync(new URL("../src/console_help.json", import.meta.url), "utf8"));
const data = {
  viewer: "operator",
  agents: [
    { agent_id: "one", role: "worker", owner: "alice" },
    { agent_id: "two", role: "reader", owner: "bob" },
  ],
  leases: [],
  messages: [],
  last_seq: 0,
};
const setup = (extra = {}) =>
  browser({
    channels: ["example/repo"],
    snapshot: async () => ({ ok: true, json: async () => data }),
    ...extra,
  });
const filterArea = (html) =>
  html.slice(
    html.indexOf('<details id="filter-disclosure"'),
    html.indexOf("</details>", html.indexOf('<details id="filter-disclosure"')),
  );

test("the Role help box is gone; a ? next to Fleet role opens and closes the role help", async () => {
  for (const writable of [false, true]) {
    const ui = await setup({ writable });
    assert.doesNotMatch(ui.html, /<details id="role-help"|<summary>Role help<\/summary>/);
    assert.match(
      filterArea(ui.html),
      /<span>Fleet role <button id="role-help"[^>]*aria-controls="role-help-panel"[^>]*>\?<\/button><\/span>/,
    );
    const panel = ui.html.slice(ui.html.indexOf('<section id="role-help-panel"'));
    for (const line of help) assert.ok(panel.includes(line), `the role help panel has: ${line}`);
    assert.equal(ui.el("role-help-panel").hidden, true);
    ui.el("role-help").onclick({ stopPropagation() {} });
    assert.equal(ui.el("role-help-panel").hidden, false);
    assert.equal(ui.el("role-help").getAttribute("aria-expanded"), "true");
    assert.equal(ui.el("role-help-close").focused, true);
    ui.el("role-help-panel").onkeydown({ key: "Escape", preventDefault() {} });
    assert.equal(ui.el("role-help-panel").hidden, true);
    assert.equal(ui.el("role-help").getAttribute("aria-expanded"), "false");
    ui.el("role-help").onclick();
    ui.el("role-help-close").onclick();
    assert.equal(ui.el("role-help-panel").hidden, true);
  }
});

test("Admin help shows one time and has the role help", async () => {
  const html = webConsolePage(true);
  assert.equal(html.match(/href="#section-admin"/g).length, 1, "one Admin help link");
  assert.doesNotMatch(html, /help-jump/);
  const admin = html.slice(html.indexOf('id="admin-help"'));
  for (const line of help.filter((line) => !line.startsWith("Owner:"))) assert.ok(admin.includes(line), line);
  assert.doesNotMatch(webConsolePage(false), /id="section-admin"|href="#section-admin"/);
});

test("each filter stays in the collapsible filter area", () => {
  for (const writable of [false, true]) {
    const area = filterArea(webConsolePage(writable));
    for (const id of [
      "search",
      "clear-search",
      "agent-filter",
      "clear-agent",
      "clear-filters",
      "outdated",
      "retired",
      "gone",
      "services",
      "role-all",
      "role-worker",
      "role-github-only",
    ])
      assert.match(area, new RegExp(`id="${id}"`), `${id} is in the filter area`);
    assert.equal(/id="owner-filters"/.test(area), writable, "the owner chips are in the filter area of a full login");
  }
});

test("the collapsed filters show the active filters on one line", async () => {
  const ui = await setup({ writable: true });
  assert.equal(ui.el("filter-summary").textContent, "role: all · owner: all · services hidden");
  ui.el("role-reader").onclick();
  ui.el("outdated").onclick();
  ui.el("gone").onclick();
  ui.el("search").value = "x";
  ui.el("search").oninput();
  ui.el("services").checked = true;
  ui.el("services").onchange();
  const owner = ui.el("owner-filters").children.find((chip) => chip.textContent === "alice");
  owner.onclick();
  assert.equal(
    ui.el("filter-summary").textContent,
    "role: reader · owner: alice · search: x · outdated only · gone shown · services shown",
  );
  ui.el("clear-filters").onclick();
  assert.equal(ui.el("filter-summary").textContent, "role: all · owner: all · services hidden");
  const viewer = await setup();
  assert.equal(viewer.el("filter-summary").textContent, "role: all · services hidden");
});

test("the browser remembers the open or closed filter area, and Reset view forgets it", async () => {
  const ui = await setup({ writable: true });
  assert.equal(ui.el("filter-disclosure").open, true, "a wide screen starts open");
  ui.el("filter-toggle").onclick();
  assert.equal(ui.storage.get("coor.console.filters"), "closed");
  const closed = await setup({ storage: ui.storage });
  assert.equal(closed.el("filter-disclosure").open, false);
  closed.el("filter-disclosure").open = false;
  closed.el("filter-toggle").onclick();
  assert.equal(closed.storage.get("coor.console.filters"), "open");
  assert.equal(
    (await setup({ storage: closed.storage, phone: true })).el("filter-disclosure").open,
    true,
    "a saved choice wins on a phone",
  );
  assert.equal((await setup({ phone: true })).el("filter-disclosure").open, false, "a phone starts closed");
  const reset = await setup({ storage: new Map([["coor.console.filters", "closed"]]) });
  reset.el("reset-view").onclick({ preventDefault() {} });
  assert.equal(reset.storage.has("coor.console.filters"), false);
  assert.equal(reset.el("filter-disclosure").open, true);
});

const modulePath = process.env.COOR_PLAYWRIGHT_PATH;
const fleet = Array.from({ length: 28 }, (_, i) => ({
  agent_id: "agent-" + String(i).padStart(2, "0"),
  role: i % 7 === 0 ? "reader" : "worker",
  owner: "owner-" + (i % 4),
  last_seen: new Date().toISOString(),
}));

test(
  "on a 1440x900 window the first Fleet row is visible with the filters collapsed",
  { skip: !modulePath, timeout: 120_000 },
  async () => {
    const { chromium } = await import(pathToFileURL(modulePath).href);
    const engine = await chromium.launch({ headless: true });
    try {
      for (const writable of [true, false]) {
        const context = await engine.newContext({ viewport: { width: 1440, height: 900 } });
        try {
          const page = await context.newPage();
          const errors = [];
          page.on("pageerror", (error) => errors.push(error.message));
          await page.route("https://console.test/**", (route) => {
            const path = new URL(route.request().url()).pathname;
            if (path === "/") return route.fulfill({ contentType: "text/html", body: webConsolePage(writable) });
            if (path === "/health")
              return route.fulfill({ json: { version: "0.1.1", commit: "abc1234", deployed_at: null } });
            if (path === "/console/channels") return route.fulfill({ json: { channels: ["example/repo"] } });
            return route.fulfill({
              json: { viewer: "web-console-operator", agents: fleet, leases: [], messages: [], last_seq: 0 },
            });
          });
          await page.goto("https://console.test/");
          await page.locator("#fleet tr").first().waitFor();
          assert.equal(await page.locator("#filter-disclosure .filters").first().isVisible(), true);
          await page.locator("#filter-toggle").click();
          assert.equal(await page.locator("#filter-disclosure .filters").first().isVisible(), false);
          assert.match(await page.locator("#filter-summary").textContent(), /^role: all · .*services hidden$/);
          const row = await page.locator("#fleet tr").first().boundingBox();
          assert.ok(row.y >= 0 && row.y + row.height <= 900, `the first Fleet row ends at ${row.y + row.height} px`);
          await page.reload();
          await page.locator("#fleet tr").first().waitFor();
          assert.equal(
            await page.locator("#filter-disclosure").getAttribute("open"),
            null,
            "the closed state stays after a reload",
          );
          await page.locator("#filter-toggle").click();
          const before = await page.locator("#fleet tr").first().boundingBox();
          await page.locator("#role-help").click();
          assert.equal(await page.locator("#role-help-panel").isVisible(), true);
          assert.deepEqual(
            await page.locator("#fleet tr").first().boundingBox(),
            before,
            "the role help does not move the Fleet table",
          );
          await page.keyboard.press("Escape");
          assert.equal(await page.locator("#role-help-panel").isVisible(), false);
          assert.equal(await page.locator('a[href="#section-admin"]').count(), writable ? 1 : 0);
          assert.deepEqual(errors, []);
        } finally {
          await context.close();
        }
      }
    } finally {
      await engine.close();
    }
  },
);

// Review of #266: a wide-screen rule must not make a touch target smaller than 44 px.
test("each button and summary keeps a 44 px touch target at every width", async () => {
  const ui = await setup();
  const style = ui.html.slice(ui.html.indexOf("<style>"), ui.html.indexOf("</style>"));
  assert.ok(style.length > 0, "the page has a style element");
  const small = [];
  for (const [, selector, body] of style.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    if (!/\b(summary|button)\b|\.help-button/.test(selector)) continue;
    // The sort buttons of the table header are older than #262 (web_console_leases.ts) and are not part of this check.
    if (selector.trim() === "thead button") continue;
    for (const [declaration, size] of body.matchAll(/min-(?:height|width):\s*(\d+(?:\.\d+)?)px/g)) {
      if (Number(size) < 44) small.push(`${selector.trim()} { ${declaration} }`);
    }
  }
  assert.deepEqual(small, [], "a rule sets a touch target under 44 px");
});
