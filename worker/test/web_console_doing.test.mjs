// The Doing column of the web console Fleet table (issue #263): broker leases, queue entries and mocked GitHub REST answers only; WHATWG DOM.
import assert from "node:assert/strict";
import { test } from "node:test";
import { browser, descendants } from "./helpers/web_console_browser.mjs";

const now = Date.parse("2026-12-03T12:00:00Z");
const minute = 60_000;
const lease = (key, holder, extra = {}) => ({
  key,
  holder,
  kind: key.startsWith("issue:") ? "work" : "file",
  taken_ms: now - 10 * minute,
  expires_ms: now + 10 * minute,
  ...extra,
});
const entry = (kind, agent, pr, extra = {}) => ({
  id: pr,
  kind,
  key: kind === "review" ? "review:" + pr : "merge:main",
  pr,
  head: "a".repeat(40),
  base: "main",
  host: "h1",
  agent,
  state: "active",
  priority: "normal",
  expires_at: now + 10 * minute,
  ...extra,
});
const ids = [
  "rev",
  "mrg",
  "fix-pr",
  "fix-issue",
  "fix-kind",
  "iss-pr",
  "iss-issue",
  "iss-closed",
  "unknown",
  "idle-file",
  "idle-wait",
  "both",
];
const fleet = {
  viewer: "operator",
  broker_time: now,
  agents: ids.map((agent_id) => ({ agent_id, role: "worker", last_seen: new Date(now).toISOString() })),
  leases: [
    lease("issue:10", "fix-pr", { pr: 50 }),
    lease("issue:11", "fix-issue"),
    lease("issue:17", "fix-kind", { kind: "fixup" }),
    lease("issue:12", "iss-pr", { pr: 52 }),
    lease("issue:13", "iss-issue"),
    lease("issue:14", "iss-closed", { pr: 54 }),
    lease("issue:15", "unknown"),
    lease("file:build/cache", "idle-file"),
    lease("issue:16", "both", { pr: 56 }),
  ],
  queue: {
    entries: [
      entry("review", "rev", 40),
      entry("merge", "mrg", 41),
      entry("review", "idle-wait", 42, { state: "waiting", expires_at: undefined }),
      entry("review", "idle-wait", 43, { expires_at: now - minute }),
      entry("review", "both", 60),
    ],
  },
  messages: [],
  last_seq: 0,
};
const issues = {
  50: { labels: ["needs-rework"] },
  11: { labels: ["conflicts", "claimed"] },
  52: { labels: ["in-review"] },
  13: { labels: ["claimed"] },
  54: { labels: ["needs-rework"], state: "closed" },
  56: { labels: ["conflicts"] },
};
const github = (answer) => async (path) => {
  const match = /^\/console\/github\/example\/repo\/issues\/(\d+)$/.exec(path);
  if (!match) return { ok: true, json: async () => fleet };
  return answer(Number(match[1]));
};
const normal = github((number) => {
  const issue = issues[number];
  if (!issue) return { ok: false, status: 500, headers: { get: () => null } };
  return {
    ok: true,
    status: 200,
    json: async () => ({
      title: "Item " + number,
      state: issue.state ?? "open",
      labels: issue.labels.map((name) => ({ name, color: "ededed" })),
    }),
  };
});
async function open(extra = {}) {
  const ui = await browser({ channels: ["example/repo"], snapshot: normal, now, ...extra });
  for (let i = 0; i < 20; i++) await ui.settle();
  return ui;
}
const row = (ui, id) => ui.el("fleet").children.find((node) => node.title === id);
const doingCell = (ui, id) => row(ui, id).children.find((cell) => cell.className === "col-doing");
const doing = (ui, id) => doingCell(ui, id).textContent;
const links = (ui, id) => descendants(doingCell(ui, id), "a").map((node) => node.href);

test("the Doing column shows review, fixup, issue, merge and idle from broker state and the GitHub reader", async () => {
  const ui = await open();
  assert.deepEqual(Object.fromEntries(ids.map((id) => [id, doing(ui, id)])), {
    rev: "review",
    mrg: "merge",
    "fix-pr": "fixup",
    "fix-issue": "fixup",
    "fix-kind": "fixup",
    "iss-pr": "issue",
    "iss-issue": "issue",
    "iss-closed": "issue",
    unknown: "issue?",
    "idle-file": "idle",
    "idle-wait": "idle",
    both: "review, fixup",
  });
  assert.deepEqual(links(ui, "rev"), ["https://github.com/example/repo/pull/40"]);
  assert.deepEqual(links(ui, "mrg"), ["https://github.com/example/repo/pull/41"]);
  assert.deepEqual(links(ui, "fix-pr"), ["https://github.com/example/repo/pull/50"]);
  assert.deepEqual(links(ui, "fix-issue"), ["https://github.com/example/repo/issues/11"]);
  assert.deepEqual(links(ui, "iss-pr"), ["https://github.com/example/repo/issues/12"]);
  assert.deepEqual(links(ui, "unknown"), ["https://github.com/example/repo/issues/15"]);
  assert.deepEqual(links(ui, "idle-file"), []);
  assert.deepEqual(links(ui, "both"), [
    "https://github.com/example/repo/pull/60",
    "https://github.com/example/repo/pull/56",
  ]);
  assert.match(descendants(doingCell(ui, "unknown"), "a")[0].title, /No GitHub data/);
  // The Status column of #268 comes before Doing.
  assert.equal(row(ui, "rev").children[4].getAttribute("data-label"), "Doing");
});

test("a rate limit shows issue? only for a lease without a PR; a lease with pr shows issue and links the issue (issue #394)", async () => {
  const limited = github(() => ({
    ok: false,
    status: 429,
    json: async () => ({ error: "rate_limited", retry_at: now + 3600_000 }),
    headers: { get: (name) => (name === "retry-after" ? "3600" : null) },
  }));
  const ui = await open({ snapshot: limited });
  for (const id of ["fix-issue", "iss-issue", "unknown"]) assert.equal(doing(ui, id), "issue?", id);
  for (const id of ["fix-pr", "iss-pr", "iss-closed"]) assert.equal(doing(ui, id), "issue", id);
  // The same link as with data: the value issue links the issue, never the PR (finding of the review of #398).
  assert.deepEqual(links(ui, "fix-pr"), ["https://github.com/example/repo/issues/10"]);
  assert.deepEqual(links(ui, "iss-pr"), ["https://github.com/example/repo/issues/12"]);
  assert.deepEqual(links(ui, "unknown"), ["https://github.com/example/repo/issues/15"]);
  assert.equal(doing(ui, "fix-kind"), "fixup", "the fixup lease kind needs no GitHub data");
  assert.equal(doing(ui, "both"), "review, issue");
  assert.equal(doing(ui, "rev"), "review");
});

test("the Doing chips filter the fleet, show in the filter summary and stay in the saved view", async () => {
  const ui = await open();
  assert.equal(ui.el("doing-all").getAttribute("aria-pressed"), "true");
  ui.el("doing-fixup").onclick();
  assert.equal(ui.el("doing-fixup").getAttribute("aria-pressed"), "true");
  assert.deepEqual(
    ui
      .el("fleet")
      .children.map((node) => node.title)
      .sort(),
    ["both", "fix-issue", "fix-kind", "fix-pr"],
  );
  assert.match(ui.el("filter-summary").textContent, /^role: all · doing: fixup · /);
  ui.el("doing-issue").onclick();
  assert.deepEqual(
    ui
      .el("fleet")
      .children.map((node) => node.title)
      .sort(),
    ["iss-closed", "iss-issue", "iss-pr", "unknown"],
    "issue includes issue?",
  );
  ui.el("doing-idle").onclick();
  assert.deepEqual(
    ui
      .el("fleet")
      .children.map((node) => node.title)
      .sort(),
    ["idle-file", "idle-wait"],
  );
  const restored = await open({ storage: ui.storage });
  assert.equal(restored.el("doing-idle").getAttribute("aria-pressed"), "true");
  assert.equal(restored.el("fleet").children.length, 2);
  restored.el("clear-filters").onclick();
  assert.equal(restored.el("doing-all").getAttribute("aria-pressed"), "true");
  assert.equal(restored.el("fleet").children.length, ids.length);
});

test("an older broker without queue entries still shows the column", async () => {
  const old = github(() => ({ ok: false, status: 500, headers: { get: () => null } }));
  const snapshot = async (path, options) =>
    path.startsWith("/console/github/") ? old(path, options) : { ok: true, json: async () => ({ ...fleet, queue: undefined }) };
  const ui = await open({ snapshot });
  assert.equal(doing(ui, "rev"), "idle");
  assert.equal(doing(ui, "unknown"), "issue?");
});
