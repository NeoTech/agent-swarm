// The labels of existing runners (NeoTech/agent-swarm#304, requirement of 2026-12-09): the checks and the audit of the broker, and the Runners box of the console; Miniflare and a fake DOM. No GitHub call: cli/src/runner has the tests with a fake GitHub.
import assert from "node:assert/strict";
import { test } from "node:test";
import { BASE, auth, startBroker } from "./support/broker.mjs";
import { ADMIN, CREATOR, HOST, call, config, hex, result, turnOn } from "./support/runners.mjs";
import { browser } from "./helpers/web_console_browser.mjs";

const CHIEF = "chief:channel-admin";

async function ready(t) {
  const mf = await startBroker();
  t.after(() => mf.dispose());
  await turnOn(mf, { labels: ["a", "b", "c", "cut"], protected_labels: ["cut"] });
  return mf;
}
const order = (mf, who, change, labels, runner = "mac-mini") => call(mf, who, { op: "labels", runner, change, labels });
const plan = (mf, id, old, next, who = CREATOR) => call(mf, who, { op: "label_plan", id, old, new: next });
const lines = async (mf) =>
  (await (await mf.dispatchFetch(`${BASE}/audit?op=runner_labels`, { headers: auth(ADMIN) })).json()).entries;

test("add, remove and set: the broker checks the plan and writes who, the runner, the old and the new labels", async (t) => {
  const mf = await ready(t);
  for (const [change, labels, old, next] of [
    ["add", ["b"], ["A"], ["A", "b"]],
    ["remove", ["b"], ["a", "b"], ["a"]],
    ["set", ["c"], ["a", "b"], ["c"]],
    ["set", [], ["a"], []],
  ]) {
    const { status, body } = await order(mf, CHIEF, change, labels);
    assert.equal(status, 201);
    const work = (await call(mf, CREATOR, { op: "work" })).body.label_changes;
    assert.deepEqual(work, [{ id: body.id, runner: "mac-mini", change, labels }]);
    assert.equal((await plan(mf, body.id, old, next)).status, 200);
    const [line] = await lines(mf);
    const show = (list) => list.map((label) => label.toLowerCase()).sort().join(",") || "none";
    assert.deepEqual([line.who, line.target], ["dev:chief", `runner mac-mini: ${show(old)} -> ${show(next)}`]);
    assert.equal((await call(mf, CREATOR, { op: "label_done", id: body.id, ok: true, code: "ok" })).status, 200);
    const shown = (await call(mf, CHIEF, { op: "label_status", id: body.id })).body;
    assert.deepEqual([shown.state, shown.new], ["done", next.map((label) => label.toLowerCase())]);
  }
  assert.equal((await lines(mf)).length, 4);
});

test("a label outside the settings, a protected label without admin and a wrong role are refused", async (t) => {
  const mf = await ready(t);
  for (const change of ["add", "remove", "set"]) {
    assert.deepEqual(result(await order(mf, ADMIN, change, ["other"])), [403, "label_not_allowed"]);
    assert.deepEqual(result(await order(mf, CHIEF, change, ["cut"])), [403, "label_protected"]);
    for (const role of ["reader", "worker", "coordinator"])
      assert.deepEqual(result(await order(mf, `x:${role}`, change, ["a"])), [403, "forbidden"], role);
  }
  assert.deepEqual(result(await order(mf, ADMIN, "add", [])), [400, "bad_request"]);
  assert.equal((await order(mf, ADMIN, "add", ["cut"])).status, 201);
  assert.equal((await lines(mf)).length, 0, "no change, no line");
});

test("the true labels of the runner decide again: a set cannot drop a protected or a foreign label in silence", async (t) => {
  const mf = await ready(t);
  for (const [who, old, code] of [
    [CHIEF, ["cut", "a"], "label_protected"],
    [ADMIN, ["gpu"], "label_not_allowed"],
  ]) {
    const { id } = (await order(mf, who, "set", ["b"])).body;
    assert.deepEqual(result(await plan(mf, id, old, ["b"])), [403, code]);
    assert.equal((await call(mf, ADMIN, { op: "label_status", id })).body.state, "failed");
    assert.equal((await lines(mf))[0].why, `failed: ${code}`);
    assert.deepEqual(result(await plan(mf, id, ["a"], ["b"])), [409, "runner_state"], "a failed order stays failed");
  }
  // A new label sends other jobs to a protected runner, so a channel-admin cannot add one.
  const { id } = (await order(mf, CHIEF, "add", ["a"])).body;
  assert.deepEqual(result(await plan(mf, id, ["cut"], ["cut", "a"])), [403, "label_protected"]);
  // A label that stays can be one that the channel does not know.
  const keep = (await order(mf, CHIEF, "add", ["a"])).body.id;
  assert.equal((await plan(mf, keep, ["gpu"], ["gpu", "a"])).status, 200);
});

test("a lost answer to a plan: the order is there again, with one audit line, and another plan is refused", async (t) => {
  const mf = await ready(t);
  const { id } = (await order(mf, ADMIN, "add", ["b"])).body;
  assert.equal((await plan(mf, id, ["a"], ["a", "b"])).status, 200);
  assert.equal((await call(mf, CREATOR, { op: "work" })).body.label_changes[0].id, id);
  assert.equal((await plan(mf, id, ["a"], ["a", "b"])).status, 200, "the same plan");
  assert.equal((await plan(mf, id, ["a", "b"], ["a", "b"])).status, 200, "GitHub has the new labels");
  assert.deepEqual(result(await plan(mf, id, ["c"], ["c", "b"])), [409, "runner_plan"]);
  assert.equal((await lines(mf)).length, 1);
});

test("the plan must be the order, only the creating agent plans, and an unknown runner fails with a line", async (t) => {
  const mf = await ready(t);
  const { id } = (await order(mf, ADMIN, "add", ["b"], "no-such-runner")).body;
  assert.deepEqual(result(await plan(mf, id, ["a"], ["a", "b", "c"])), [409, "runner_plan"]);
  assert.deepEqual(result(await plan(mf, id, ["a"], ["b"])), [409, "runner_plan"]);
  for (const who of [ADMIN, HOST]) assert.deepEqual(result(await plan(mf, id, [], ["b"], who)), [403, "forbidden"]);
  assert.deepEqual(result(await call(mf, CREATOR, { op: "label_done", id, ok: true, code: "ok" })), [409, "runner_state"]);
  assert.equal((await call(mf, CREATOR, { op: "label_done", id, ok: false, code: "unknown_runner" })).status, 200);
  const [line] = await lines(mf);
  assert.deepEqual([line.target, line.why], ["runner no-such-runner: add b", "failed: unknown_runner"]);
  assert.deepEqual(result(await call(mf, ADMIN, { op: "label_status", id: hex(16) })), [404, "not_found"]);
  await config(mf, { creator: null });
  assert.deepEqual(result(await order(mf, ADMIN, "add", ["b"])), [409, "runners_off"]);
});

test("the list shows the labels of each runner of the repository, as the creating agent read them", async (t) => {
  const mf = await ready(t);
  assert.deepEqual((await call(mf, "r:reader", { op: "list" })).body.github, { at: null, runners: [] });
  const runners = [{ id: 4, name: "mac-mini", status: "online", busy: true, labels: ["a", "GPU"] }];
  assert.deepEqual(result(await call(mf, ADMIN, { op: "inventory", runners })), [403, "forbidden"]);
  for (const bad of [{ name: "x\u001b[31m" }, { name: "<img>" }, { labels: ["a\nb"] }, { status: "?" }, { extra: 1 }])
    assert.equal((await call(mf, CREATOR, { op: "inventory", runners: [{ ...runners[0], ...bad }] })).status, 400);
  assert.equal((await call(mf, CREATOR, { op: "inventory", runners })).status, 200);
  const { github } = (await call(mf, "r:reader", { op: "list" })).body;
  assert.deepEqual(github.runners, runners);
  assert.ok(!Number.isNaN(Date.parse(github.at)));
  for (const role of ["bridge", "ci-reporter"])
    assert.deepEqual(result(await call(mf, `x:${role}`, { op: "list" })), [403, "forbidden"], role);
});

test("the console shows the hosts and the runners as text, and hides the box without them", async () => {
  const now = Date.parse("2026-12-11T10:00:00Z");
  const base = { viewer: "operator", broker_time: now, agents: [], leases: [], messages: [], last_seq: 0 };
  const open = (runners) =>
    browser({
      channels: ["neotech/camcraft"],
      saved: "neotech/camcraft",
      now,
      snapshot: async () => ({ ok: true, json: async () => ({ ...base, runners }) }),
    });
  assert.equal((await open(undefined)).el("section-runners").hidden, true);
  const ui = await open({
    hosts: [{ host: "host-one", state: "approved", labels: ["a"], protected_labels: [] }],
    runners: [
      { name: "coor-host-one-1", state: "started", labels: ["a"] },
      { name: "coor-host-one-0", state: "ended", labels: ["a"] },
    ],
    github: { at: null, runners: [{ name: "mac-mini", status: "online", busy: true, labels: ["cut", "b"] }] },
  });
  assert.equal(ui.el("section-runners").hidden, false);
  assert.deepEqual(
    ui.el("runners-list").children.map((row) => row.textContent),
    ["Host host-one · approved · a", "Runner coor-host-one-1 · started · a", "GitHub mac-mini · online, busy · cut, b"],
  );
});
