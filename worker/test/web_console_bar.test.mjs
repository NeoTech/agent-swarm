// The top bar, its links, the theme button and the first screen of the web console (NeoTech/agent-swarm#438); WHATWG DOM; Playwright uses mocked requests only.
import assert from "node:assert/strict";
import { test } from "node:test";
import { pathToFileURL } from "node:url";
import { runInNewContext } from "node:vm";
import { webConsolePage } from "../dist/web_console_page.js";
import { browser, choose } from "./helpers/web_console_browser.mjs";

const data = { viewer: "operator", agents: [], leases: [], messages: [], last_seq: 0 };
const setup = (extra = {}) =>
  browser({
    channels: ["example/one", "example/two"],
    saved: "example/one",
    snapshot: async () => ({ ok: true, json: async () => data }),
    ...extra,
  });
const bar = (html) => html.slice(html.indexOf("<header"), html.indexOf("</header>"));

test("the bar has the title, the channel, the section links, the outside links and the theme button, in this order", () => {
  for (const writable of [false, true]) {
    const html = webConsolePage(writable);
    const top = bar(html);
    const order = ["<h1>coor console</h1>", 'id="channel"', 'id="load"', 'id="jump-fleet"', ">GitHub</a>", 'id="theme"'];
    const places = order.map((part) => top.indexOf(part));
    assert.ok(!places.includes(-1), `${order[places.indexOf(-1)]} is in the bar`);
    assert.deepEqual(
      places,
      [...places].sort((a, b) => a - b),
    );
    assert.equal(/id="jump-send"/.test(top), writable);
    const links = [...top.matchAll(/<a href="(https:[^"]+)" target="_blank" rel="noopener noreferrer"[^>]*>([^<]+)<\/a>/g)];
    assert.deepEqual(
      links.map((match) => [match[2], match[1]]),
      [
        ["GitHub", "https://github.com/NeoTech/agent-swarm"],
        ["Docs", "https://github.com/NeoTech/agent-swarm#readme"],
        ["craftydevs.org", "https://craftydevs.org"],
      ],
    );
    assert.doesNotMatch(html, /<select id="theme"/);
    // Fleet is the first section of the page: only the filter line is between it and the bar.
    assert.match(html, /<\/header>[\s\S]*id="filter-disclosure"[\s\S]*<details id="section-fleet"/);
    assert.equal(html.match(/<details id="section-[a-z]+"/)[0], '<details id="section-fleet"');
  }
});

test("Open channel shows only while the picked channel is not the open one", async () => {
  const ui = await setup();
  assert.equal(ui.el("load").hidden, true, "the saved channel is open");
  choose(ui, "channel", "example/two");
  assert.equal(ui.el("load").hidden, false);
  choose(ui, "channel", "example/one");
  assert.equal(ui.el("load").hidden, true);
  choose(ui, "channel", "example/two");
  ui.el("load").onclick();
  await ui.settle();
  assert.equal(ui.el("load").hidden, true, "the picked channel is open now");
  // Other: the field shows; an empty name and the name of the open channel give no button.
  choose(ui, "channel", "");
  assert.equal(ui.el("other-label").hidden, false);
  assert.equal(ui.el("load").hidden, true);
  for (const [name, hidden] of [
    ["example/three", false],
    [" Example/TWO ", true],
  ]) {
    ui.el("other").value = name;
    ui.el("other").oninput();
    assert.equal(ui.el("load").hidden, hidden, name);
  }
  ui.el("reset-view").onclick({ preventDefault() {} });
  choose(ui, "channel", "example/two");
  assert.equal(ui.el("load").hidden, false, "after Reset view no channel is open");
});

test("a failed channel list leaves a typed channel that can be opened", async () => {
  const ui = await setup({ listFails: true, saved: "" });
  assert.equal(ui.el("other-label").hidden, false);
  ui.el("other").value = "example/typed";
  ui.el("other").oninput();
  assert.equal(ui.el("load").hidden, false);
});

test("the theme button toggles from the system theme, names its action and saves the choice", async () => {
  for (const dark of [false, true]) {
    const [first, second] = dark ? ["light", "dark"] : ["dark", "light"];
    const ui = await setup({ dark });
    const label = () => ui.el("theme").getAttribute("aria-label");
    assert.equal(ui.root.getAttribute("data-theme"), "auto", "the system theme is the default");
    assert.equal(label(), `Switch to ${first} theme`);
    assert.equal(ui.storage.has("theme"), false);
    ui.el("theme").onclick();
    assert.equal(ui.root.getAttribute("data-theme"), first);
    assert.equal(ui.storage.get("theme"), first);
    assert.equal(label(), `Switch to ${second} theme`);
    ui.el("theme").onclick();
    assert.equal(ui.storage.get("theme"), second);
  }
  // The label follows a change of the system theme; a saved choice does not change.
  const ui = await setup();
  ui.system.matches = true;
  ui.system.change();
  assert.equal(ui.el("theme").getAttribute("aria-label"), "Switch to light theme");
  const saved = await setup({ storage: new Map([["theme", "light"]]), dark: true });
  saved.system.change();
  assert.equal(saved.root.getAttribute("data-theme"), "light");
  const blocked = await setup({ storageFails: true });
  blocked.el("theme").onclick();
  assert.equal(blocked.root.getAttribute("data-theme"), "dark", "the button works without storage");
});

test("the saved theme is set before the style, so the first paint has it", () => {
  const html = webConsolePage(true);
  assert.match(html, /^<!doctype html>\s*<html lang="en" data-theme="auto">/);
  const script = /<script id="theme-boot">([\s\S]*?)<\/script>/.exec(html);
  assert.ok(script.index < html.indexOf("<style>"), "the script is before the style and the body");
  const boot = (getItem) => {
    const set = [];
    runInNewContext(script[1], {
      localStorage: { getItem },
      document: { documentElement: { setAttribute: (...pair) => set.push(pair) } },
    });
    return set;
  };
  assert.deepEqual(boot(() => "dark"), [["data-theme", "dark"]]);
  assert.deepEqual(boot(() => "light"), [["data-theme", "light"]]);
  for (const other of [null, "auto", '"><img>']) assert.deepEqual(boot(() => other), []);
  const refuse = () => {
    throw new Error("Storage disabled");
  };
  assert.deepEqual(boot(refuse), []);
});

const modulePath = process.env.COOR_PLAYWRIGHT_PATH;
const at = Date.now();
const people = ["alice", "bob"];
const fleet = Array.from({ length: 42 }, (_, i) => ({
  agent_id: ["builder", "reviewer", "scout"][i % 3] + "-" + String(i + 1).padStart(2, "0"),
  role: ["worker", "worker", "scout", "coordinator"][i % 4],
  owner: people[i % 2],
  last_seen: new Date(at - (i + 1) * 40_000).toISOString(),
  live_state: i < 30 ? "live" : "gone",
  status:
    i % 5 === 4
      ? { state: "sleeping", since: new Date(at - 300_000).toISOString(), until: new Date(at + 900_000).toISOString(), text: "idle x5" }
      : { state: "session", since: new Date(at - (i + 2) * 60_000).toISOString() },
}));
const leases = fleet.slice(0, 8).map((agent, i) => ({
  key: "issue:" + (101 + i),
  holder: agent.agent_id,
  kind: i % 3 ? "work" : "review",
  taken_ms: at - (i + 1) * 900_000,
  expires_ms: at + 600_000,
}));
const hosts = Array.from({ length: 6 }, (_, h) => ({
  host: "h-" + (0x1a2b3c4d + h * 0x01010101).toString(16),
  agents: fleet
    .filter((_, i) => i % 6 === h)
    .map((agent, n) => ({
      agent_id: agent.agent_id,
      host: "h",
      load_1m: h === 1 ? 21.4 : 2.1 + h,
      cores: 10,
      memory_free_mb: 9000 + h * 4000,
      disk_free_mb: h ? 400_000 + h * 90_000 : 3_308_870,
      builds: h < 2 ? 2 : 0,
      build_limit: h < 2 ? 3 : null,
      runner: "none",
      usage: null,
      windows: null,
      capacity: n ? null : "full",
      age_ms: 60_000 * (n + 1),
      stale: false,
      flags: h === 1 ? ["overloaded"] : [],
    })),
}));
const snapshot = { viewer: "web-console-operator", broker_time: at, agents: fleet, leases, messages: [], last_seq: 0, hosts };

test(
  "on a 1440x900 window the bar is one line and Fleet shows without a scroll",
  { skip: !modulePath, timeout: 120_000 },
  async () => {
    const { chromium } = await import(pathToFileURL(modulePath).href);
    const engine = await chromium.launch({ headless: true });
    try {
      for (const colorScheme of ["light", "dark"]) {
        const context = await engine.newContext({ viewport: { width: 1440, height: 900 }, colorScheme });
        try {
          const page = await context.newPage();
          const errors = [];
          page.on("pageerror", (error) => errors.push(error.message));
          await page.route("https://console.test/**", (route) => {
            const path = new URL(route.request().url()).pathname;
            if (path === "/") return route.fulfill({ contentType: "text/html", body: webConsolePage(true) });
            if (path === "/health")
              return route.fulfill({ json: { version: "0.1.1", commit: "abc1234", deployed_at: null } });
            if (path === "/console/channels")
              return route.fulfill({ json: { channels: ["example/project", "example/other"] } });
            if (path.startsWith("/console/github/")) return route.fulfill({ status: 404, json: {} });
            return route.fulfill({ json: snapshot });
          });
          await page.addInitScript(() => {
            if (!localStorage.getItem("coor.console.channel"))
              localStorage.setItem("coor.console.channel", "example/project");
          });
          await page.goto("https://console.test/");
          await page.locator("#fleet tr").first().waitFor();
          const box = (selector) => page.locator(selector).first().boundingBox();
          const top = await box(".top-bar");
          assert.ok(top.height <= 56, `the bar is ${top.height} px high`);
          for (const selector of ["#channel", "#jump-fleet", "#jump-admin", ".bar-end a", "#bell", "#theme"]) {
            const part = await box(selector);
            assert.ok(part.y >= top.y && part.y + part.height <= top.y + top.height + 1, `${selector} is in the line`);
            assert.ok(part.x + part.width <= 1440, `${selector} is on the screen`);
          }
          assert.equal(
            await page.locator(".console-nav").evaluate((node) => node.scrollWidth <= node.clientWidth),
            true,
            "the section links need no scroll",
          );
          const heading = await box("#fleet-heading");
          assert.ok(heading.y < 160, `Fleet starts at ${heading.y} px`);
          const row = await page.locator("#fleet tr").nth(7).boundingBox();
          assert.ok(row.y + row.height <= 900, `eight fleet rows show; the eighth ends at ${row.y + row.height} px`);
          assert.equal(await page.locator("#load").isVisible(), false);
          assert.equal(await page.locator("#hosts-heading").textContent(), "Hosts: 6 machines · 2 busy · 1 high load");
          assert.equal(await page.locator(".host-group").first().isVisible(), false);
          if (process.env.COOR_SCREENSHOT_DIR)
            await page.screenshot({ path: `${process.env.COOR_SCREENSHOT_DIR}/console-default-${colorScheme}.png` });

          // The icon is the one of the theme in use, and the choice stays after a reload.
          const shown = async () => [await page.locator(".icon-moon").isVisible(), await page.locator(".icon-sun").isVisible()];
          const dark = colorScheme === "dark";
          assert.deepEqual(await shown(), [!dark, dark]);
          await page.locator("#theme").click();
          assert.deepEqual(await shown(), [dark, !dark]);
          await page.reload();
          await page.locator("#fleet tr").first().waitFor();
          assert.equal(await page.locator("html").getAttribute("data-theme"), dark ? "light" : "dark");

          await page.locator("#channel").selectOption("example/other");
          assert.equal(await page.locator("#load").isVisible(), true);
          assert.ok((await box(".top-bar")).height <= 56, "the bar is one line with Open channel");

          // The open section and one open card, as a person sees them.
          await page.locator("#section-hosts > summary").click();
          assert.equal(await page.locator(".host-group").count(), 6);
          await page.locator(".host-group > summary").first().click();
          assert.equal(await page.locator(".host-group").first().locator(".host-agent").count(), 7);
          assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
          if (process.env.COOR_SCREENSHOT_DIR)
            await page
              .locator("#section-hosts")
              .screenshot({ path: `${process.env.COOR_SCREENSHOT_DIR}/console-hosts-${colorScheme}.png` });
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
