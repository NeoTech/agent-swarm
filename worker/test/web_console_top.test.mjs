// The tight top section of the web console (issue #262): role help popover, collapsible filters, one Admin help link; WHATWG DOM; Playwright uses mocked requests only.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { pathToFileURL } from "node:url";
import { webConsolePage } from "../dist/web_console_page.js";
import { browser, choose } from "./helpers/web_console_browser.mjs";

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

test("the Role help box is gone; a ? next to Role opens and closes the role help", async () => {
  for (const writable of [false, true]) {
    const ui = await setup({ writable });
    assert.doesNotMatch(ui.html, /<details id="role-help"|<summary>Role help<\/summary>/);
    assert.match(
      filterArea(ui.html),
      /<label>Role <select id="role-filter">.*<\/select><\/label><button id="role-help"[^>]*aria-controls="role-help-panel"[^>]*>\?<\/button>/,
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
      "role-filter",
      "doing-filter",
    ])
      assert.match(area, new RegExp(`id="${id}"`), `${id} is in the filter area`);
    assert.equal(/id="owner-filter"/.test(area), writable, "the owner choice is in the filter area of a full login");
    // Issue #438: role, doing and owner are selects, not rows of pills.
    assert.equal(area.match(/class="chip"/g).length, 4, "only Outdated, Retired, Gone and Clear filters are buttons");
  }
});

const chips = (ui) => ui.el("filter-chips").children;

// Issue #438: each active filter is a chip that a person can remove; a default value shows no chip.
test("each active filter is a removable chip on the filter line", async () => {
  const ui = await setup({ writable: true });
  assert.equal(chips(ui).length, 0, "the default view has no active filter");
  choose(ui, "role-filter", "reader");
  choose(ui, "doing-filter", "idle");
  ui.el("outdated").onclick();
  ui.el("retired").onclick();
  ui.el("gone").onclick();
  ui.el("search").value = "x";
  ui.el("search").oninput();
  ui.el("agent-filter").value = "two";
  ui.el("agent-filter").oninput();
  ui.el("services").checked = true;
  ui.el("services").onchange();
  choose(ui, "owner-filter", "owner:bob");
  const labels = [
    "role: reader",
    "doing: idle",
    "owner: bob",
    "search: x",
    "agent: two",
    "outdated only",
    "retired shown",
    "gone shown",
    "services shown",
  ];
  assert.deepEqual(
    chips(ui).map((chip) => chip.textContent),
    labels.map((label) => label + " ×"),
  );
  assert.equal(chips(ui)[0].getAttribute("aria-label"), "Remove the filter role: reader");
  // A chip removes only its filter; the focus goes to the chip that takes its place.
  while (chips(ui).length > 0) {
    const [first] = chips(ui);
    first.onclick();
    labels.shift();
    assert.deepEqual(
      chips(ui).map((chip) => chip.textContent),
      labels.map((label) => label + " ×"),
    );
    assert.equal((chips(ui)[0] ?? ui.el("filter-toggle")).focused, true);
  }
  assert.equal(ui.el("role-filter").value, "all");
  assert.equal(ui.el("doing-filter").value, "all");
  assert.equal(ui.el("owner-filter").value, "");
  assert.equal(ui.el("search").value + ui.el("agent-filter").value, "");
  assert.equal(ui.el("services").checked, false);
  assert.equal(JSON.parse(ui.storage.get("coor.console.view")).role, "all", "a removed filter is not in the saved view");
  choose(ui, "role-filter", "worker");
  ui.el("clear-filters").onclick();
  assert.equal(chips(ui).length, 0);
});

test("the poll does not draw the chips or the owner choices again", async () => {
  const ui = await setup({ writable: true });
  choose(ui, "role-filter", "worker");
  const chip = chips(ui)[0],
    option = ui.el("owner-filter").children[0];
  ui.intervals.find((timer) => timer.ms === 5000).fn();
  await ui.settle();
  assert.equal(chips(ui)[0], chip);
  assert.equal(ui.el("owner-filter").children[0], option, "an open list stays open");
});

test("the filters start closed, the browser remembers the choice, and Reset view forgets it", async () => {
  for (const phone of [false, true])
    assert.equal((await setup({ phone })).el("filter-disclosure").open, false, "the default is closed");
  const ui = await setup({ writable: true });
  ui.el("filter-toggle").onclick();
  assert.equal(ui.storage.get("coor.console.filters"), "open");
  const opened = await setup({ storage: ui.storage });
  assert.equal(opened.el("filter-disclosure").open, true);
  opened.el("filter-toggle").onclick();
  assert.equal(opened.storage.get("coor.console.filters"), "closed");
  const reset = await setup({ storage: new Map([["coor.console.filters", "open"]]) });
  reset.el("reset-view").onclick({ preventDefault() {} });
  assert.equal(reset.storage.has("coor.console.filters"), false);
  assert.equal(reset.el("filter-disclosure").open, false);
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
          assert.equal(await page.locator("#filter-disclosure .filters").first().isVisible(), false);
          const row = await page.locator("#fleet tr").first().boundingBox();
          assert.ok(row.y >= 0 && row.y + row.height <= 900, `the first Fleet row ends at ${row.y + row.height} px`);
          await page.locator("#filter-toggle").click();
          await page.reload();
          await page.locator("#fleet tr").first().waitFor();
          assert.equal(await page.locator("#filter-disclosure .filters").first().isVisible(), true, "the open state stays");
          await page.locator("#role-filter").selectOption("worker");
          await page.locator("#filter-chips button").click();
          assert.equal(await page.locator("#role-filter").inputValue(), "all");
          assert.equal(await page.locator("#filter-toggle").evaluate((node) => node === document.activeElement), true);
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
