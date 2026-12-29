// Lease churn and release reasons of issue #264: the broker cycle record on local SQLite, the churn rules, and the console snapshot in local Miniflare. No Cloudflare account.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { CHURN_DEFAULTS, LeaseCycles, churnRules, churning } from "../dist/lease_churn.js";
import { LeaseDesk } from "../dist/lease_desk.js";
import { MessageLog } from "../dist/log.js";
import { WorkflowDesk } from "../dist/workflow_desk.js";
import { parseWorkflow } from "../dist/workflow_rules.js";
import { BASE, release, startBroker, take } from "./support/broker.mjs";
import { storage } from "./support/sqlite.mjs";

const CHANNEL = "example/test";
const MIN = 60_000;
const T0 = Date.parse("2026-12-02T20:30:00.000Z");
const TIMES = { ttlMs: 15 * MIN, reviewLimitMs: 90 * MIN };
const work = (key) => ({ key, kind: "work", modules: [], pr: null, branch: null });

function setup() {
  const db = storage();
  const log = new MessageLog(db);
  return { db, log, desk: new LeaseDesk(db, log, TIMES), cycles: new LeaseCycles(db) };
}
function ok(answer) {
  assert.ok(answer.status >= 200 && answer.status < 300, JSON.stringify(answer.body));
  return answer;
}
/** One hold of `minutes` that starts at `start`; returns the release answer. */
function cycle(f, agent, key, start, minutes, reason = null) {
  ok(f.desk.take(CHANNEL, agent, work(key), start));
  return ok(f.desk.release(CHANNEL, agent, key, start + minutes * MIN, null, undefined, reason));
}
function churnAt(f, now, rules = CHURN_DEFAULTS) {
  const live = f.db.sql.exec("SELECT key, taken_ms FROM leases").toArray();
  return churning(f.cycles.list(now - rules.churn_window_min * MIN), live, rules, now);
}

test("three short holds in two hours churn; one agent or several agents count the same", () => {
  const f = setup();
  cycle(f, "uma-codex", "issue:2646", T0, 1, "no work: needs a person");
  cycle(f, "m3-codex", "issue:2646", T0 + 1 * MIN, 1);
  assert.deepEqual(churnAt(f, T0 + 3 * MIN), [], "two cycles do not churn");
  cycle(f, "uma-codex", "issue:2646", T0 + 5 * MIN, 2, "no work: needs a person");
  assert.deepEqual(churnAt(f, T0 + 8 * MIN), [
    {
      key: "issue:2646",
      cycles: 3,
      agents: ["uma-codex", "m3-codex"],
      last_ms: T0 + 7 * MIN,
      last_reason: "no work: needs a person",
      reasons: [{ reason: "no work: needs a person", count: 2 }],
    },
  ]);
  const one = setup();
  for (const minute of [0, 10, 20]) cycle(one, "solo", "issue:9", T0 + minute * MIN, 4.99);
  assert.equal(churnAt(one, T0 + 30 * MIN)[0]?.cycles, 3, "one agent alone also churns");
});

test("the record keeps the newest 2,000 cycles", () => {
  const { cycles } = setup();
  for (let n = 1; n <= 2002; n++) cycles.record(`issue:${n}`, "uma-codex", T0, T0 + n, null);
  const kept = cycles.list(0).map((row) => row.key);
  assert.deepEqual([kept.length, kept[0], kept.at(-1)], [2000, "issue:3", "issue:2002"]);
});

test("a fourth hold of 10 minutes ends the churn, while it is held and after its release", () => {
  const f = setup();
  for (const minute of [0, 3, 6]) cycle(f, "a", "issue:1", T0 + minute * MIN, 1);
  assert.equal(churnAt(f, T0 + 8 * MIN).length, 1);
  ok(f.desk.take(CHANNEL, "b", work("issue:1"), T0 + 9 * MIN));
  assert.equal(churnAt(f, T0 + 12 * MIN).length, 1, "a hold of 3 minutes is still short");
  assert.deepEqual(churnAt(f, T0 + 14 * MIN), [], "a live hold of 5 minutes ends the churn");
  ok(f.desk.release(CHANNEL, "b", "issue:1", T0 + 19 * MIN));
  assert.deepEqual(churnAt(f, T0 + 20 * MIN), [], "a released hold of 10 minutes ends the churn");
  for (const minute of [21, 23, 25]) cycle(f, "a", "issue:1", T0 + minute * MIN, 1);
  assert.equal(churnAt(f, T0 + 27 * MIN)[0]?.cycles, 3, "only the cycles after the long hold count");
});

test("cycles older than the window do not count, and the channel rules change the three numbers", () => {
  const f = setup();
  for (const minute of [0, 10, 20]) cycle(f, "a", "issue:5", T0 + minute * MIN, 1);
  assert.equal(churnAt(f, T0 + 120 * MIN).length, 1);
  assert.deepEqual(churnAt(f, T0 + 122 * MIN), [], "the first cycle is out of the 2 hour window");
  assert.deepEqual(churnAt(f, T0 + 30 * MIN, churnRules({ churn_cycles: 4 })), []);
  assert.deepEqual(churnAt(f, T0 + 30 * MIN, churnRules({ churn_window_min: 15 })), []);
  assert.deepEqual(churnAt(f, T0 + 30 * MIN, churnRules({ churn_short_min: 1 })), [], "a 1 minute hold is not short");
  assert.equal(churnAt(f, T0 + 30 * MIN, churnRules({ churn_cycles: 2 })).length, 1);
  assert.deepEqual(churnRules(undefined), { churn_cycles: 3, churn_window_min: 120, churn_short_min: 5 });
  assert.deepEqual(churnRules({ churn_cycles: 1, churn_window_min: 2000, churn_short_min: 1.5 }), CHURN_DEFAULTS);
});

test("a release reason is in the event and the body; a release without a reason still works", () => {
  const f = setup();
  const reason = "needs a person: Hurco WinMax evidence";
  const with_ = cycle(f, "uma-codex", "issue:2646", T0, 1, reason);
  assert.equal(with_.body.reason, reason);
  const without = cycle(f, "m3-codex", "issue:2646", T0 + 2 * MIN, 1);
  assert.equal(Object.hasOwn(without.body, "reason"), false, "an old client gets the old answer");
  const events = f.log.replay(0, 100, T0 + 5 * MIN).messages.filter((m) => m.lease?.op === "release");
  assert.equal(events[0].lease.reason, reason);
  assert.equal(events[0].body, `uma-codex released issue:2646 (${reason})`);
  assert.equal(Object.hasOwn(events[1].lease, "reason"), false);
  assert.equal(events[1].body, "m3-codex released issue:2646");
  assert.deepEqual(
    f.cycles.list(0).map((c) => [c.holder, c.reason]),
    [
      ["uma-codex", reason],
      ["m3-codex", null],
    ],
  );
});

test("the churn rules are admin queue rules with ranges, and an absent rule keeps the old state", () => {
  const parse = (fields) => parseWorkflow(JSON.stringify({ op: "rules", kind: "review", reason: "churn", ...fields }));
  assert.equal(parse({ churn_cycles: 4, churn_window_min: 60, churn_short_min: 10 }).ok, true);
  for (const bad of [
    { churn_cycles: 1 },
    { churn_cycles: 33 },
    { churn_window_min: 9 },
    { churn_window_min: 1441 },
    { churn_short_min: 0 },
    { churn_short_min: 2.5 },
    { churn_short_min: "5" },
  ])
    assert.equal(parse(bad).ok, false, JSON.stringify(bad));
  assert.equal(parseWorkflow(JSON.stringify({ op: "list", kind: "review", churn_cycles: 3 })).ok, false);
  const db = storage();
  const workflow = new WorkflowDesk(db, new MessageLog(db));
  const admin = { agent: "admin", role: "admin", actor: "admin", limits: null };
  const before = workflow.snapshot().rules;
  assert.equal(Object.hasOwn(before, "churn_cycles"), false);
  const input = parse({ churn_cycles: 4 }).value;
  const refused = workflow.run(CHANNEL, input, { ...admin, agent: "w", role: "worker", actor: "w" }, T0);
  assert.equal(refused.status, 403);
  assert.equal(workflow.run(CHANNEL, input, admin, T0).status, 200);
  assert.deepEqual(workflow.snapshot().rules, { ...before, churn_cycles: 4 });
});

test("the console snapshot lists a churning lease with its last reason (local broker)", async (t) => {
  const password = randomBytes(32).toString("base64url");
  const mf = await startBroker({
    bindings: { COOR_WEB_CONSOLE_VIEW: `observer:${createHash("sha256").update(password).digest("hex")}` },
  });
  t.after(() => mf.dispose());
  const reasons = ["no work: needs a person", undefined, "no work: needs a person"];
  for (const [index, reason] of reasons.entries()) {
    const agent = index === 1 ? "m3-codex" : "uma-codex";
    assert.equal((await take(mf, agent, { key: "issue:2646", kind: "work" })).status, 201);
    const answer = await release(mf, agent, "issue:2646", reason === undefined ? {} : { reason });
    assert.equal(answer.status, 200, JSON.stringify(answer.body));
  }
  const response = await mf.dispatchFetch(`${BASE.replace("http:", "https:")}/console?after=0`, {
    headers: { Authorization: `Basic ${Buffer.from(`observer:${password}`).toString("base64")}` },
  });
  assert.equal(response.status, 200);
  const snapshot = await response.json();
  assert.equal(snapshot.churn.length, 1);
  assert.equal(snapshot.churn[0].key, "issue:2646");
  assert.equal(snapshot.churn[0].cycles, 3);
  assert.deepEqual(snapshot.churn[0].agents, ["uma-codex", "m3-codex"]);
  assert.equal(snapshot.churn[0].last_reason, "no work: needs a person");
  const released = snapshot.messages.filter((m) => m.lease?.op === "release").map((m) => m.lease.reason ?? null);
  assert.deepEqual(released, ["no work: needs a person", null, "no work: needs a person"]);
});
