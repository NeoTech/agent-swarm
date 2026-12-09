// PR leases in the web console (issue #293): GitHub REST "Get an issue" marks a pull request with pull_request; all requests use local stubs.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";
import { shapeIssue } from "../dist/github_meta.js";
import { browser, descendants } from "./helpers/web_console_browser.mjs";

const cases = JSON.parse(readFileSync(new URL("../../schema/pr-lease-refs.json", import.meta.url), "utf8"));
const now = Date.parse("2026-01-01T12:00:00Z");
const live = { expires_ms: now + 600000, taken_ms: now - 60000 };
const data = {
  agents: [
    { agent_id: "uma", role: "worker" },
    { agent_id: "other", role: "worker" },
  ],
  leases: [
    { key: "issue:5380", holder: "uma", ...live },
    { key: "issue:9", holder: "other", ...live },
    { key: "issue:4081", holder: "uma", ...live },
    { key: "issue:77", holder: "other", ...live },
  ],
  messages: [{ seq: 1, from: "uma", to: "all", ts: now, kind: "lease", lease: { key: "issue:5380", op: "take" } }],
  last_seq: 1,
  broker_time: now,
};
const github = {
  5380: { title: "Rework the cutter", labels: [], pull_request: { url: "x" }, body: "Refs #4081" },
  4081: { title: "Cutter is slow", labels: [] },
  9: { title: "Another issue", labels: [] },
  77: { title: "PR of another agent", labels: [], pull_request: {}, body: "Fixes #4081" },
};
const response = (body) => ({ ok: true, status: 200, json: async () => body, headers: { get: () => null } });
async function page(snapshot = data) {
  const calls = [];
  const view = await browser({
    channels: ["example/repo"],
    snapshot: async (path) => {
      if (!path.startsWith("/console/github/")) return response(snapshot);
      calls.push(path);
      // The page gets what the broker sends: the output of shapeIssue (the contract of issue #394).
      return response(shapeIssue(github[path.split("/").pop()]));
    },
  });
  await view.settle();
  return { ...view, calls };
}
const keys = (node) => descendants(node, "a").filter((a) => a.className === "lease-key");

test("a lease on a pull request shows pr:N with the PR title and its /pull/ link; an issue lease is unchanged", async () => {
  const view = await page();
  assert.deepEqual(
    [...view.calls].sort(),
    [5380, 4081, 77, 9].map((n) => "/console/github/example/repo/issues/" + n).sort(),
    "no new GitHub call: the issue read tells PR or issue",
  );
  for (const id of ["fleet", "leases"]) {
    const links = keys(view.el(id));
    const pr = links.find((a) => a.textContent === "pr:5380");
    assert.equal(pr?.href, "https://github.com/example/repo/pull/5380");
    const issue = links.find((a) => a.textContent === "issue:4081");
    assert.equal(issue?.href, "https://github.com/example/repo/issues/4081");
    assert.ok(!links.some((a) => a.textContent === "issue:5380"));
    assert.match(view.el(id).textContent, /Rework the cutter/);
  }
  const message = descendants(view.el("messages"), "a").find((a) => a.textContent === "pr:5380");
  assert.equal(message?.href, "https://github.com/example/repo/pull/5380");
});

test("a PR row follows the issue row it references when the same agent holds both", async () => {
  const view = await page();
  const uma = descendants(view.el("fleet"), "span").filter((s) => /lease-line/.test(s.className));
  const order = (lines) => lines.map((line) => keys(line)[0]?.textContent);
  const fleetLines = uma.filter((line) => ["issue:4081", "pr:5380"].includes(keys(line)[0]?.textContent));
  assert.deepEqual(order(fleetLines), ["issue:4081", "pr:5380"]);
  assert.match(fleetLines[1].className, /lease-grouped/);
  assert.doesNotMatch(fleetLines[0].className, /lease-grouped/);
  const cards = view.el("leases").children.map((card) => card.dataset.key);
  assert.deepEqual(cards, ["issue:9", "issue:4081", "issue:5380", "issue:77"], "a PR of another holder is not grouped");
  const other = uma.find((line) => keys(line)[0]?.textContent === "pr:77");
  assert.doesNotMatch(other.className, /lease-grouped/);
});

test("the pr field of an issue lease groups the PR lease without a body reference", async () => {
  const snapshot = {
    ...data,
    leases: [
      { key: "issue:5380", holder: "uma", ...live },
      { key: "issue:9", holder: "uma", pr: 5380, ...live },
    ],
  };
  const saved = github[5380];
  github[5380] = { ...saved, body: "No reference" };
  try {
    const view = await page(snapshot);
    assert.deepEqual(
      view.el("leases").children.map((card) => card.dataset.key),
      ["issue:9", "issue:5380"],
    );
  } finally {
    github[5380] = saved;
  }
});

test("the PR body references match the shared cases", async () => {
  const view = await page();
  for (const { body, refs } of cases.cases) {
    view.context.caseBody = body;
    assert.deepEqual(Array.from(runInNewContext("prRefs(caseBody)", view.context)), refs, String(body));
  }
});
