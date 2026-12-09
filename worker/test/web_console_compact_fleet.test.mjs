// Compact fleet checks for issue #199 from WHATWG DOM and W3C CSS media queries; all requests use local stubs.
import assert from "node:assert/strict";
import { test } from "node:test";
import { cssRules } from "./helpers/css_rules.mjs";
import { browser, descendants } from "./helpers/web_console_browser.mjs";

const now = Date.parse("2026-01-01T12:00:00Z");
const title = "Adaptive clearing leaves a rim on a closed pocket ".repeat(3).trim();
const fleet = () => ({
  agents: [
    { agent_id: "idle-new", role: "worker", last_seen: new Date(now - 60_000).toISOString(), client_version: "0.1.2" },
    {
      agent_id: "busy-old",
      role: "worker",
      last_seen: new Date(now - 3_600_000).toISOString(),
      client_version: "0.1.1",
    },
    { agent_id: "idle-old", role: "worker", last_seen: new Date(now - 7_200_000).toISOString(), client_version: null },
    { agent_id: "busy-new", role: "worker", last_seen: new Date(now - 120_000).toISOString(), client_version: "0.1.2" },
  ],
  leases: [
    { key: "issue:123456", kind: "work", holder: "busy-old", taken_ms: now - 5 * 60_000 },
    { key: "review", kind: "review", pr: 77, holder: "busy-new", taken_ms: now - 2 * 3_600_000 },
  ],
  messages: [],
  last_seq: 0,
  broker_time: now,
  broker: { latest_release: "0.1.2" },
});
const setup = async (options = {}) => {
  let data = fleet();
  // Issue #219: the page reads the fixture time, so its ages and an equal snapshot do not depend on the runner speed.
  const ui = await browser({
    now,
    channels: ["example/repo"],
    snapshot: async (path) => ({
      ok: true,
      json: async () => (path.startsWith("/console/github/") ? { title, labels: [{ name: "P3", color: "d93f0b" }] } : data),
    }),
    ...options,
  });
  await ui.settle();
  return { ...ui, set: (next) => (data = next) };
};
const names = (ui) => ui.el("fleet").children.map((row) => row.children[0].textContent);
const cell = (row, name) => row.children.find((node) => node.className === "col-" + name);

test("agents with live leases come first, then the others by last seen", async () => {
  const ui = await setup();
  assert.deepEqual(names(ui), ["busy-new", "busy-old", "idle-new", "idle-old"]);
  assert.equal(ui.el("mobile-sort").value, "leases:desc");
  assert.deepEqual(
    ui.el("fleet").children.map((row) => row.className),
    ["fleet-row fleet-busy", "fleet-row fleet-busy", "fleet-row", "fleet-row"],
  );
  ui.el("sort-agent").onclick();
  assert.deepEqual(names(ui), ["busy-new", "busy-old", "idle-new", "idle-old"].sort());
  ui.el("reset-view").onclick({ preventDefault() {} });
  assert.equal(ui.el("mobile-sort").value, "leases:desc");
});

test("the version cell is empty when the client is current and shows the update mark when it is outdated", async () => {
  const ui = await setup();
  const row = (id) => ui.el("fleet").children.find((item) => item.title === id);
  for (const id of ["busy-new", "idle-new", "idle-old"]) {
    assert.equal(cell(row(id), "version").textContent, "", id);
    assert.equal(cell(row(id), "version").children.length, 0, id);
  }
  const old = cell(row("busy-old"), "version");
  assert.match(old.textContent, /update: v0\.1\.1 → v0\.1\.2/);
  assert.match(old.children[0].className, /version-amber/);
});

test("a fleet lease line shows the full key, the cached title, the kind and a short age", async () => {
  const ui = await setup();
  const [busyNew, busyOld] = ui.el("fleet").children;
  const line = (row) => descendants(cell(row, "leases"), "span").find((node) => node.className.includes("lease-line"));
  const work = line(busyOld);
  assert.equal(work.children[0].textContent, "issue:123456");
  assert.equal(work.children[0].href, "https://github.com/example/repo/issues/123456");
  assert.equal(work.children[1].className, "github-title");
  assert.equal(work.children[1].textContent, title);
  assert.equal(work.children[3].textContent, "work");
  assert.equal(work.children[4].textContent, "5m");
  const review = line(busyNew);
  assert.equal(review.children[0].textContent, "review");
  assert.equal(review.children[3].textContent, "review");
  assert.equal(review.children[4].textContent, "⏳ 2h 0m");
  // The default key rule wraps and does not cut. Issue #305: the desktop fleet rule cuts a key only when it is wider than its cell.
  const defaults = cssRules(ui.html).filter((item) => item.selector.split(",").some((s) => s.trim() === ".lease-key"));
  assert.ok(
    defaults.some((item) => item.body.includes("overflow-wrap:anywhere")),
    "the default key rule exists",
  );
  for (const item of defaults) assert.doesNotMatch(item.body, /text-overflow/);
  assert.match(ui.html, /\.github-title\{[^}]*text-overflow:ellipsis/);
  assert.equal(descendants(cell(busyOld, "seen"), "time")[0].textContent, "1h");
});

test("a new lease kind redraws the fleet and an equal snapshot keeps the rows", async () => {
  const ui = await setup();
  const first = ui.el("fleet").children[0];
  await ui.context.refresh();
  assert.equal(ui.el("fleet").children[0], first, "an equal snapshot keeps the row");
  const next = fleet();
  next.leases[1].kind = "fixup";
  ui.set(next);
  await ui.context.refresh();
  assert.notEqual(ui.el("fleet").children[0], first);
  assert.match(ui.el("fleet").children[0].textContent, /fixup/);
});

test("fleet cells carry column classes for the compact phone card", async () => {
  for (const writable of [false, true]) {
    const ui = await setup({ writable });
    const row = ui.el("fleet").children[0];
    assert.deepEqual(
      row.children.map((node) => node.className),
      writable
        ? ["col-agent", "col-owner", "col-role", "col-seen", "col-status", "col-doing", "col-leases", "col-version"]
        : ["col-agent", "col-role", "col-seen", "col-status", "col-doing", "col-leases", "col-version"],
    );
    const phone = ui.html.match(/@media\(max-width:700px\)\{\n #fleet tr\.fleet-row\{([^}]*)\}/);
    assert.ok(phone, "the phone card rule exists");
    assert.match(phone[1], /display:grid/);
    assert.match(ui.html, /#fleet td\.col-leases,#fleet td\.col-version\{grid-column:1\/-1/);
    assert.match(ui.html, /#fleet td\.col-leases:empty,#fleet td\.col-version:empty\{display:none\}/);
  }
});

test("dashboard mode hides filters and help and ignores the saved filters", async () => {
  const savedView = { search: "nothing-matches", sort: "agent", direction: "asc" };
  const ui = await setup({ location: { search: "?dashboard=1" }, savedView, writable: true });
  assert.equal(ui.root.getAttribute("data-dashboard"), "1");
  assert.equal(ui.el("search").value ?? "", "");
  assert.deepEqual(names(ui), ["busy-new", "busy-old", "idle-new", "idle-old"]);
  assert.match(ui.html, /:root\[data-dashboard\] :is\(#filter-disclosure,\[id\$="-help"\]/);
  ui.el("sort-agent").onclick();
  assert.equal(ui.storage.get("coor.console.view"), JSON.stringify(savedView), "dashboard mode does not save a view");
  const plain = await setup({ location: { search: "?dashboard=0" } });
  assert.ok(!plain.root.getAttribute("data-dashboard"));
});
