// Owner feedback regression tests from issue #143 and WHATWG DOM APIs; no network.
import assert from "node:assert/strict";
import { test } from "node:test";
import { runInNewContext } from "node:vm";
import { readFileSync } from "node:fs";
import { browser, descendants } from "./helpers/web_console_browser.mjs";

const data = {
  viewer: "operator",
  agents: [{ agent_id: "one", role: "worker" }],
  leases: [],
  messages: [{ seq: 1, from: "one", to: "all", body: "<script>", ok: true, count: 2, empty: null }],
  last_seq: 1,
};
const setup = (extra = {}) =>
  browser({
    writable: true,
    channels: ["example/repo"],
    snapshot: async () => ({ ok: true, json: async () => data }),
    ...extra,
  });

test("messages keep metadata and body inline and colour JSON without HTML", async () => {
  const ui = await setup();
  const summary = descendants(ui.el("messages"), "summary")[0];
  assert.equal(descendants(summary, "div").length, 0);
  assert.match(summary.textContent, /#1.*one → all.*<script>/);
  const pre = descendants(ui.el("messages"), "pre")[0];
  assert.deepEqual(JSON.parse(pre.textContent), data.messages[0]);
  for (const kind of ["key", "string", "number", "boolean", "null"])
    assert.ok(descendants(pre, "span").some((n) => n.className === "json-" + kind));
  assert.equal(descendants(pre, "script").length, 0);
});

test("sections save disclosure state and navigation opens them", async () => {
  const ui = await setup();
  assert.equal(ui.el("section-messages").open, false);
  ui.el("section-fleet").open = false;
  ui.el("section-fleet").ontoggle();
  const restored = await setup({ storage: ui.storage });
  assert.equal(restored.el("section-fleet").open, false);
  restored.el("jump-fleet").onclick({ preventDefault() {} });
  assert.equal(restored.el("section-fleet").open, true);
  assert.match(ui.html, /position:sticky/);
  assert.ok(ui.html.indexOf('id="admin-help"') > ui.html.indexOf('id="send"'));
});

test("filters clear independently and reset includes sections", async () => {
  const ui = await setup();
  ui.el("search").value = "x";
  ui.el("agent-filter").value = "one";
  ui.el("clear-agent").onclick();
  assert.equal(ui.el("search").value, "x");
  ui.el("clear-search").onclick();
  assert.equal(ui.el("search").value, "");
  ui.el("services").checked = true;
  ui.el("clear-filters").onclick();
  assert.equal(ui.el("services").checked, false);
  assert.match(ui.html, />Clear filters</);
  assert.match(ui.html, /title="Reset[^" ]*|title="Reset filters/);
});

test("role help matches permissions and works on cells and chips", async () => {
  const ui = await setup();
  const help = runInNewContext("ROLE_HELP", ui.context);
  const docs = readFileSync(new URL("../../docs/permissions.md", import.meta.url), "utf8");
  for (const [role, description] of Object.entries(help)) {
    assert.ok(docs.includes(description));
    assert.equal(ui.el("role-" + role).title, description);
  }
  const cell = ui.el("fleet").children[0].children[2];
  assert.equal(cell.title, help.worker);
  cell.onclick({ stopPropagation() {} });
  assert.equal(ui.el("role-tip").textContent, help.worker);
  ui.el("role-tip").onclick();
  assert.equal(ui.el("role-tip").textContent, "");
  ui.el("role-reader").onclick();
  assert.equal(ui.el("role-tip").textContent, help.reader);
});

test("each role has a working chip from one list, also ci-reporter, and a saved ci-reporter view stays (#190)", async () => {
  const { ROLES } = await import("../dist/token_rules.js");
  const fleet = { ...data, agents: [...data.agents, { agent_id: "ci-main", role: "ci-reporter" }] };
  const snapshot = async () => ({ ok: true, json: async () => fleet });
  const ui = await setup({ snapshot });
  const roles = runInNewContext("roles", ui.context);
  const help = runInNewContext("ROLE_HELP", ui.context);
  assert.deepEqual(new Set(roles), new Set(["all", ...ROLES, "github-only"]), "one chip for each token role");
  for (const role of Object.keys(help)) assert.ok(roles.includes(role), `the role tip of ${role} has a chip`);
  for (const role of roles) assert.match(ui.html, new RegExp(`id="role-${role}"`), `the page has the chip ${role}`);
  // Before the fix the chip had a tip but no filter click: TypeError "choose is not a function".
  ui.el("role-ci-reporter").onclick();
  assert.equal(ui.el("role-tip").textContent, help["ci-reporter"]);
  assert.equal(ui.el("role-ci-reporter").getAttribute("aria-pressed"), "true");
  assert.equal(ui.el("role-all").getAttribute("aria-pressed"), "false");
  assert.equal(ui.el("fleet").children.length, 1);
  assert.match(ui.el("fleet").textContent, /ci-main/);
  const restored = await setup({ storage: ui.storage, snapshot });
  assert.equal(restored.el("role-ci-reporter").getAttribute("aria-pressed"), "true", "the saved view keeps the role");
  assert.equal(restored.el("fleet").children.length, 1);
});

test("templates fill login, select placeholders and require confirmation", async () => {
  const ui = await setup();
  ui.el("template").value = "3";
  ui.el("template").onchange();
  assert.match(ui.el("body").value, /Hello from operator:/);
  ui.el("template").value = "0";
  ui.el("template").onchange();
  assert.equal(ui.el("body").value.slice(ui.el("body").selectionStart, ui.el("body").selectionEnd), "<host>");
  ui.el("body").onkeydown({ key: "Tab", preventDefault() {} });
  assert.equal(ui.el("body").value.slice(ui.el("body").selectionStart, ui.el("body").selectionEnd), "<time>");
  ui.el("to").value = "one";
  ui.context.confirm = () => false;
  const before = ui.requests.length;
  ui.el("submit").onclick();
  await ui.settle();
  assert.equal(ui.requests.length, before);
  assert.match(ui.el("placeholders").textContent, /Fill in <host> first/);
});

test("health footer links a safe commit and detects deployment changes", async () => {
  let value = { version: "0.1.1", commit: "abc1234", deployed_at: "2026-01-01T12:00:00Z" };
  const ui = await setup({ health: async () => ({ ok: true, json: async () => value }) });
  assert.match(ui.el("broker-version").textContent, /broker 0.1.1 · abc1234 · deployed/);
  assert.equal(
    descendants(ui.el("broker-version"), "a")[0].href,
    "https://github.com/NeoTech/agent-swarm/commit/abc1234",
  );
  assert.equal(ui.el("new-version").hidden, true);
  value = { ...value, deployed_at: "2026-01-02T12:00:00Z" };
  ui.intervals.find((timer) => timer.ms === 30000).fn();
  await ui.settle();
  assert.equal(ui.el("new-version").hidden, false);
  value = { ...value, commit: "javascript:alert(1)" };
  ui.intervals.find((timer) => timer.ms === 30000).fn();
  await ui.settle();
  assert.equal(descendants(ui.el("broker-version"), "a")[0].href, undefined);
});

test("refresh shows only errors and update time has a local hover tip", async () => {
  let fail = false;
  const ui = await setup({
    snapshot: async () => (fail ? { ok: false, status: 503 } : { ok: true, json: async () => data }),
  });
  assert.equal(ui.el("status").textContent, "");
  assert.match(ui.el("updated").textContent, /^updated \d+ s ago$/);
  assert.equal(ui.el("updated").title, new Date(runInNewContext("updatedAt", ui.context)).toLocaleString());
  fail = true;
  ui.intervals.find((timer) => timer.ms === 5000).fn();
  await ui.settle();
  assert.match(ui.el("status").textContent, /Update failed:.*503, retrying/);
  fail = false;
  ui.intervals.find((timer) => timer.ms === 5000).fn();
  await ui.settle();
  assert.equal(ui.el("status").textContent, "");
  assert.doesNotMatch(ui.html, /Last update:|Updated\./);
});

test("navigation keys ignore input, open mobile filters and top follows scroll", async () => {
  // Issue #219: the `g` prefix has a 1500 ms window. The test clock moves only when the test moves it.
  let clock = Date.parse("2026-01-01T12:00:00Z");
  const ui = await setup({ now: () => clock });
  const key = (value, target = {}) => ui.context.document.onkeydown({ key: value, target, preventDefault() {} });
  ui.el("filter-disclosure").open = false;
  key("/");
  assert.equal(ui.el("filter-disclosure").open, true);
  assert.equal(ui.el("search").focused, true);
  key("g");
  clock += 1499;
  key("m");
  assert.equal(ui.el("section-messages").open, true);
  ui.el("section-messages").open = false;
  key("g");
  clock += 1500;
  key("m");
  assert.equal(ui.el("section-messages").open, false, "the g prefix ends after 1500 ms");
  key("g", { tagName: "TEXTAREA" });
  key("m", { tagName: "TEXTAREA" });
  assert.equal(ui.el("section-messages").open, false);
  ui.context.window.scrollY = 900;
  ui.context.window.onscroll();
  assert.equal(ui.el("top").hidden, false);
  ui.context.window.scrollY = 0;
  ui.context.window.onscroll();
  assert.equal(ui.el("top").hidden, true);
});

test("each lease kind uses the shared age thresholds and explains them", async () => {
  const ui = await setup();
  const table = JSON.parse(readFileSync(new URL("../src/lease_age.json", import.meta.url), "utf8"));
  assert.deepEqual(table, { work: [3, 5], research: [4, 8], short: [1.5, 3] });
  for (const kind of ["work", "research", "review", "unknown"]) {
    const [amber, red] = table[kind] || table.short;
    for (const [hours, tone] of [
      [amber - 1 / 3600000, ""],
      [amber, "lease-age-yellow"],
      [red - 1 / 3600000, "lease-age-yellow"],
      [red, "lease-age-red"],
    ]) {
      assert.equal(runInNewContext(`leaseAge(0, ${hours * 3600000}, '${kind}').tone`, ui.context), tone);
    }
    const node = runInNewContext(`agedLease({key:'review',taken_ms:0,kind:'${kind}'})`, ui.context);
    assert.match(
      descendants(node, "span").at(-1).title,
      new RegExp("amber after " + amber + " h; red after " + red + " h"),
    );
  }
});
