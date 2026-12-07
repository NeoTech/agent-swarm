// The switch and the rules of the merge train of NeoTech/agent-swarm#349 (docs/decisions/349-merge-train.md section 5): off by default, the mode off changes nothing, the refusals, the bounds and the solo flag. Local SQLite, broker clock.

import { test } from "node:test";
import assert from "node:assert/strict";
import { headOf, trainFixture } from "./support/train.mjs";

/** A classic merge flow: enqueue, next, check and release of two PRs. Answers the answers, without lease ids. */
function classic(f) {
  const answers = [];
  const keep = (a) => {
    const body = JSON.parse(JSON.stringify(a.body), (k, v) => (k === "lease_id" || k === "at" ? undefined : v));
    answers.push([a.status, body]);
    return a.body;
  };
  for (const pr of [1, 2]) keep(f.run({ op: "enqueue", ...f.id("merge", pr) }, `author-${pr}`));
  for (const pr of [1, 2]) {
    const taken = keep(f.next());
    keep(f.run({ op: "check", ...f.id("merge", pr), lease_id: taken.lease_id }));
    keep(f.run({ op: "release", ...f.id("merge", pr), lease_id: taken.lease_id }));
  }
  keep(f.run({ op: "list", kind: "merge" }));
  return answers;
}
const scrub = (state) => JSON.parse(JSON.stringify(state), (k, v) => (k === "lease_id" ? undefined : v));

test("the mode off changes nothing: same stored state, answers and events as a channel that never set it", () => {
  const never = trainFixture();
  const off = trainFixture();
  // Each train rule set and then the mode off: the train rules stay stored, the mode is off.
  off.ok(off.rules({ train: false }));
  const plain = classic(never);
  const switched = classic(off);
  assert.deepEqual(switched, plain, "the same answers");
  assert.deepEqual(scrub(off.stored()), scrub(never.stored()), "the same stored state");
  const names = (f) =>
    f
      .events()
      .map((e) => e.event)
      .filter((n) => n !== "queue_rules");
  assert.deepEqual(names(off), names(never), "the same events");
  // The recorded fixture of a classic channel: no train field in the state, the list answer or the rules.
  const stored = never.stored();
  assert.deepEqual(Object.keys(stored).sort(), ["entries", "manual", "rules", "serial"]);
  assert.deepEqual(Object.keys(stored.rules).sort(), ["agent_limit", "host_limit", "review_limit"]);
  const list = never.list();
  assert.deepEqual(Object.keys(list).sort(), ["entries", "hold", "main", "mode", "rules"]);
  assert.deepEqual(Object.keys(list.rules).sort(), [
    "agent_limit",
    "host_limit",
    "merge_queue_max",
    "review_limit",
    "review_queue_max",
  ]);
  assert.ok(!never.events().some((e) => e.event.startsWith("train_")));
});

test("each train op refuses with train_off while the mode is off and no train is live", () => {
  const f = trainFixture();
  f.enqueue(5);
  const t = { id: 1, lease_id: "A".repeat(16), base_head: undefined, members: [{ pr: 5, head: headOf(5) }] };
  for (const answer of [f.build(t, 1), f.started(t, "0".repeat(40), 1), f.stop(t, "test")])
    assert.deepEqual([answer.status, answer.body.error.code], [409, "train_off"]);
  assert.ok(f.next().status === 201 && f.next().body.lease_id !== undefined, "next stays a classic merge lease");
});

test("train: true needs require_clean_review, and require_clean_review cannot go off while train is on", () => {
  const f = trainFixture();
  const needs = f.rules({ train: true });
  assert.deepEqual([needs.status, needs.body.error.code], [409, "train_needs_review"]);
  assert.equal(f.stored().rules.train, undefined, "a refused change stores nothing");
  f.trainOn();
  const off = f.rules({ require_clean_review: false });
  assert.deepEqual([off.status, off.body.error.code], [409, "train_needs_review"]);
  assert.equal(f.ok(f.rules({ train: false, require_clean_review: false })).train, undefined);
});

test("require_clean_review cannot go off while a train is live, also with train: false in the same command", () => {
  const f = trainFixture();
  f.enqueue(1);
  f.trainOn();
  f.next();
  const off = f.rules({ train: false, require_clean_review: false });
  assert.deepEqual([off.status, off.body.error.code], [409, "train_live"]);
  assert.equal(f.stored().rules.require_clean_review, true, "a refused change stores nothing");
  assert.equal(f.stored().rules.train, true);
  assert.equal(f.rules({ train: false }).status, 200, "other rule changes stay allowed");
});

test("while train is on, rules and list show each train rule in force, also the defaults", () => {
  const f = trainFixture();
  const rules = f.trainOn();
  assert.deepEqual(
    [rules.train, rules.train_max, rules.train_split, rules.train_start_min, rules.train_timeout_min],
    [true, 4, "bisect", 60, 120],
  );
  assert.deepEqual([rules.train_job_min, rules.train_solo_paths], [90, [".github/"]]);
  assert.deepEqual(f.list().trains, []);
  assert.deepEqual(Object.keys(f.stored().rules).sort(), [
    "agent_limit",
    "host_limit",
    "require_clean_review",
    "review_limit",
    "train",
  ]);
});

test("train_timeout_min below train_job_min + 15 gets train_timeout_short; the bounds of train_job_min", () => {
  const f = trainFixture();
  const short = f.rules({ train_timeout_min: 100 });
  assert.deepEqual([short.status, short.body.error.code], [409, "train_timeout_short"]);
  assert.equal(f.rules({ train_job_min: 4 }).status, 400);
  assert.equal(f.rules({ train_job_min: 226 }).status, 400);
  assert.equal(f.ok(f.rules({ train_job_min: 5 })).train_job_min, 5);
  assert.equal(f.rules({ train_job_min: 225 }).body.error.code, "train_timeout_short", "120 < 225 + 15");
  f.ok(f.rules({ train_job_min: 225, train_timeout_min: 240 }));
  assert.deepEqual([f.stored().rules.train_job_min, f.stored().rules.train_timeout_min], [225, 240]);
  for (const bad of [
    { train_max: 1 },
    { train_max: 9 },
    { train_split: "halves" },
    { train_start_min: 9 },
    { train_solo_paths: [] },
    { train_solo_paths: ["../x"] },
    { train_solo_paths: ["/abs"] },
    { train: "yes" },
  ])
    assert.equal(f.rules(bad).status, 400, JSON.stringify(bad));
  assert.equal(f.run({ op: "rules", kind: "merge", train_max: 3, reason: "x" }, "w", "worker").status, 403);
});

test("solo: a worker sets it, only an admin clears it, and a solo entry forms a train of one", () => {
  const f = trainFixture();
  f.enqueue(1);
  f.enqueue(2, { solo: true });
  f.enqueue(3);
  f.trainOn();
  const set = f.run({ op: "solo", kind: "merge", ...f.id("merge", 1), solo: true }, "merger");
  assert.equal(set.body.solo, true);
  const clear = f.run({ op: "solo", kind: "merge", ...f.id("merge", 1), solo: false, reason: "not floor" }, "merger");
  assert.deepEqual([clear.status, clear.body.error.code], [403, "forbidden"]);
  assert.equal(f.run({ op: "solo", kind: "merge", ...f.id("merge", 1), solo: false }, "boss", "admin").status, 400);
  let t = f.next().body.train;
  assert.deepEqual(
    t.members.map((m) => m.pr),
    [1],
    "a solo entry at the head forms a train of one",
  );
  t = f.ok(f.stop(t, "test stop")).train;
  assert.equal(t.state, "void");
  f.ok(f.admin({ op: "solo", kind: "merge", ...f.id("merge", 1), solo: false, reason: "not a floor PR" }));
  t = f.next().body.train;
  assert.deepEqual(
    t.members.map((m) => m.pr),
    [1],
    "a solo entry ends the formation: no entry passes it",
  );
});
