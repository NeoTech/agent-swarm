// Churning leases and release reasons in the web console (issue #264): fake snapshots only; WHATWG DOM.
import assert from "node:assert/strict";
import { test } from "node:test";
import { browser, descendants } from "./helpers/web_console_browser.mjs";

const now = Date.parse("2026-12-03T04:40:00Z");
const MIN = 60_000;
const reason = "needs a person: Hurco WinMax evidence";
const base = {
  viewer: "operator",
  broker_time: now,
  agents: [
    { agent_id: "uma-codex", role: "worker", last_seen: new Date(now).toISOString() },
    { agent_id: "m3-codex", role: "worker", last_seen: new Date(now).toISOString() },
  ],
  leases: [{ key: "issue:2646", holder: "uma-codex", kind: "work", taken_ms: now - MIN, expires_ms: now + 14 * MIN }],
  messages: [
    {
      seq: 1,
      ts: new Date(now - 5 * MIN).toISOString(),
      from: "uma-codex",
      to: "all",
      kind: "lease",
      body: `uma-codex released issue:2646 (${reason})`,
      lease: { op: "release", key: "issue:2646", reason },
    },
    {
      seq: 2,
      ts: new Date(now - 4 * MIN).toISOString(),
      from: "m3-codex",
      to: "all",
      kind: "lease",
      body: "m3-codex released issue:2646",
      lease: { op: "release", key: "issue:2646" },
    },
  ],
  last_seq: 2,
};
const churn = [
  {
    key: "issue:2646",
    cycles: 4,
    agents: ["uma-codex", "m3-codex"],
    last_ms: now - 4 * MIN,
    last_reason: reason,
    reasons: [
      { reason, count: 2 },
      { reason: "no work", count: 1 },
    ],
  },
];
const open = (snapshot) =>
  browser({ channels: ["neotech/camcraft"], now, snapshot: async () => ({ ok: true, json: async () => snapshot }) });
const badges = (node) => descendants(node, "span").filter((span) => span.className === "churn-badge");

test("a churning lease has a badge in the Leases list and on the Fleet row of its holder", async () => {
  const ui = await open({ ...base, churn });
  assert.equal(badges(ui.el("leases")).length, 1);
  const holder = ui.el("fleet").children.find((row) => row.title === "uma-codex");
  const other = ui.el("fleet").children.find((row) => row.title === "m3-codex");
  assert.equal(badges(holder).length, 1);
  assert.equal(badges(other).length, 0, "an agent that does not hold the lease has no badge");
  assert.match(badges(holder)[0].title, /4 short holds.*Last reason: needs a person/);
});

test("the Churning box shows the lease link, cycles, agents, last time, last reason and each reason count", async () => {
  const ui = await open({ ...base, churn });
  assert.equal(ui.el("churn-box").hidden, false);
  const text = ui.el("churn-list").textContent;
  assert.match(
    text,
    /issue:2646 · 4 cycles · uma-codex, m3-codex · last 4 min ago · last reason: needs a person: Hurco WinMax evidence/,
  );
  assert.match(text, /Reasons: needs a person: Hurco WinMax evidence \(2\); no work \(1\)/);
  assert.equal(descendants(ui.el("churn-list"), "a")[0].href, "https://github.com/neotech/camcraft/issues/2646");
  assert.match(
    ui.html,
    /<details id="section-fleet"[^>]*><summary>.*<\/summary>\s*<section id="churn-box"[^>]*hidden>[\s\S]*<tbody id="fleet">/,
    "the box is in the Fleet section, above the table (#438: Fleet is the first section)",
  );
});

test("the box is hidden and no badge shows when no lease churns, also for an older broker", async () => {
  for (const snapshot of [{ ...base, churn: [] }, base, { ...base, churn: [{ key: 7 }, null] }]) {
    const ui = await open(snapshot);
    assert.equal(ui.el("churn-box").hidden, true);
    assert.equal(badges(ui.el("leases")).length + badges(ui.el("fleet")).length, 0);
  }
});

test("the feed shows the release reason, and a release without a reason shows none", async () => {
  const ui = await open({ ...base, churn });
  const lines = ui.el("messages").children.map((card) => card.children[0].textContent);
  assert.ok(lines.some((line) => /released issue:2646 - needs a person: Hurco WinMax evidence$/.test(line)));
  assert.ok(lines.some((line) => /m3-codex → all · .*released issue:2646$/.test(line)));
});

// Issue #332: a person clears one item of the box after they act on it.
const clearButtons = (ui) =>
  descendants(ui.el("churn-list"), "button").filter((button) => button.className === "churn-clear");
const writable = (clear, snapshot) =>
  browser({
    channels: ["neotech/camcraft"],
    now,
    writable: true,
    snapshot: async (path) => (path.endsWith("/churn/clear") ? clear : { ok: true, json: async () => snapshot() }),
  });
/** The 5 second poll of the page. */
const poll = async (ui) => {
  await ui.intervals.find((entry) => entry.ms === 5000).fn();
  await ui.settle();
};

test("a writable console has a Clear button on each item; the item leaves the box at once", async () => {
  const item = { key: "issue:5540", cycles: 3, agents: ["m3-codex"], last_ms: now - 2 * MIN };
  let current = { ...base, churn: [...churn, item] };
  const ui = await writable({ ok: true, json: async () => ({ key: "issue:5540", cleared: true }) }, () => current);
  assert.equal(clearButtons(ui).length, 2);
  await clearButtons(ui)
    .find((node) => node.title.includes("issue:5540"))
    .onclick();
  const request = ui.requests.find((entry) => entry.path.endsWith("/churn/clear"));
  assert.equal(request.path, "/v1/channels/neotech/camcraft/churn/clear");
  assert.equal(request.options.method, "POST");
  assert.deepEqual(JSON.parse(request.options.body), { key: "issue:5540" });
  const text = ui.el("churn-list").textContent;
  assert.doesNotMatch(text, /issue:5540/, "the cleared item leaves the box before the next snapshot");
  assert.match(text, /issue:2646/, "the other item stays");
  assert.match(ui.el("status").textContent, /Cleared issue:5540/);
  await poll(ui);
  assert.doesNotMatch(
    ui.el("churn-list").textContent,
    /issue:5540/,
    "a snapshot from before the clear keeps it hidden",
  );
  current = { ...base, churn: [...churn, { ...item, cycles: 4, last_ms: now - MIN }] };
  await poll(ui);
  assert.match(ui.el("churn-list").textContent, /issue:5540 · 4 cycles/, "a newer release shows it again");
});

test("a clear of an item that already left the box says that nothing changed", async () => {
  const ui = await writable({ ok: true, json: async () => ({ key: "issue:2646", cleared: false }) }, () => ({
    ...base,
    churn,
  }));
  await clearButtons(ui)[0].onclick();
  assert.match(ui.el("status").textContent, /issue:2646 is not in the Churning box now\. Nothing changed\./);
  assert.doesNotMatch(ui.el("churn-list").textContent, /issue:2646/);
  assert.equal(badges(ui.el("leases")).length, 0, "the badge goes with the item");
});

test("a refused clear keeps the item and says why; a read-only console has no Clear button", async () => {
  const ui = await writable({ ok: false, status: 403, json: async () => ({}) }, () => ({ ...base, churn }));
  await clearButtons(ui)[0].onclick();
  assert.match(ui.el("churn-list").textContent, /issue:2646/);
  assert.equal(clearButtons(ui)[0].disabled, false);
  assert.match(ui.el("status").textContent, /Clear failed: Request refused: HTTP 403/);
  const viewer = await open({ ...base, churn });
  assert.equal(clearButtons(viewer).length, 0);
});
