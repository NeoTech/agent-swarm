// The failure cases of the merge train of NeoTech/agent-swarm#349 (docs/decisions/349-merge-train.md section 9) and the gate alarm, on the queue desk with local SQLite and a broker clock.

import { test } from "node:test";
import assert from "node:assert/strict";
import { MIN, T0, sha, trainFixture } from "./support/train.mjs";
import { nextTrainDeadline } from "../dist/train_form.js";
import { exportWorkflow, parseWorkflowState } from "../dist/backup_workflow.js";

/** A channel in train mode with a train of `prs`, built and testing. */
function testing(prs, rules = {}) {
  const f = trainFixture();
  for (const pr of prs) f.enqueue(pr);
  f.trainOn(rules);
  let t = f.next().body.train;
  t = f.ok(f.build(t, prs.length, sha(1))).train;
  return { f, t, cand: t.candidates[0].commit };
}
const tick = (f) => f.run({ op: "list", kind: "merge" }, "ticker");
const states = (f) =>
  Object.fromEntries(
    f
      .list()
      .entries.filter((e) => e.kind === "merge")
      .map((e) => [e.pr, e.state]),
  );

test("case 1: a moved head stops the train; that member leaves the queue, the others wait at their old place", () => {
  const { f, t } = testing([1, 2, 3]);
  const ended = f.ok(f.stop(t, "head moved: #2")).train;
  assert.deepEqual([ended.state, ended.reason], ["void", "head moved: #2"]);
  assert.deepEqual(states(f), { 1: "waiting", 3: "waiting" });
  assert.deepEqual(
    f.events("train_removed").map((e) => [e.pr, e.to]),
    [[2, "author-2"]],
  );
  assert.deepEqual(
    f.next().body.train.members.map((m) => m.pr),
    [1, 3],
    "the train forms again",
  );
});

test("case 2: no train_started before the start deadline voids the train; two timeouts in a row set the hold", () => {
  const { f, cand } = testing([1, 2]);
  assert.equal(nextTrainDeadline(f.stored()), T0 + 60 * MIN, "the alarm waits for the start deadline");
  f.at(T0 + 60 * MIN - 1);
  tick(f);
  assert.equal(f.list().trains.length, 1);
  f.at(T0 + 60 * MIN);
  tick(f);
  assert.deepEqual(f.list().trains, []);
  assert.equal(f.events("train_void")[0].reason, "gate timeout");
  assert.deepEqual(states(f), { 1: "waiting", 2: "waiting" });
  assert.equal(f.result({ id: 1 }, cand, 1, "green").body.error.code, "stale_result", "a late result is stale");
  // The second timeout: started, then no result before the deadline.
  let t = f.next().body.train;
  t = f.ok(f.build(t, 2, sha(1))).train;
  f.ok(f.started(t, t.candidates[0].commit, 7));
  f.at(f.now() + 120 * MIN - 1);
  tick(f);
  assert.equal(f.list().trains.length, 1, "train_started moved the deadline to its timeout");
  f.at(f.now() + 1);
  tick(f);
  assert.deepEqual(f.list().trains, []);
  assert.deepEqual(f.list().hold, { hold: true, reason: "train gate timeout" }, "a runner fault is likely");
});

test("case 2: the next candidate of a split starts its times again; a closed candidate has no alarm", () => {
  const { f, t: first, cand } = testing([1, 2]);
  f.at(T0 + 10 * MIN);
  let t = f.ok(f.result(first, cand, 1, "red")).train;
  assert.equal(nextTrainDeadline(f.stored()), null, "no candidate is open: no gate alarm is due");
  t = f.ok(f.confirm(t, cand, 1)).train;
  t = f.ok(f.build(t, 1)).train;
  f.at(T0 + 65 * MIN);
  tick(f);
  assert.equal(f.list().trains.length, 1, "60 minutes from the second train_built, not from the first");
  f.at(T0 + 70 * MIN);
  tick(f);
  assert.deepEqual(f.list().trains, []);
});

test("case 3: the base moved during a landing: train_land with base_moved stops the train, base_head stays", () => {
  const { f, t: built, cand } = testing([1, 2, 3]);
  let t = f.ok(f.result(built, cand, 1, "green")).train;
  t = f.ok(f.land(t, t.members[0], sha(700))).train;
  const ended = f.ok(f.land(t, t.members[0], sha(701), { base_moved: true })).train;
  assert.deepEqual([ended.state, ended.reason, ended.base_head], ["stopped", "base moved", sha(700)]);
  assert.deepEqual(ended.landed, [1, 2], "the merged members stay merged");
  assert.deepEqual(states(f), { 3: "waiting" });
  assert.equal(f.events("train_stopped")[0].main_head, sha(701), "the hand commit is only in the event");
});

test("case 4: a conflict in the candidate removes that member; the train forms again without it", () => {
  const f = trainFixture();
  for (const pr of [1, 2, 3]) f.enqueue(pr);
  f.trainOn();
  const t = f.next().body.train;
  assert.equal(f.ok(f.stop(t, "conflicts in candidate: #2")).train.state, "void");
  assert.deepEqual(
    f.next().body.train.members.map((m) => m.pr),
    [1, 3],
  );
});

test("case 4, refresh_order on: a base conflict keeps the entry and its place; a flagged entry is skipped, not a stop", () => {
  const f = trainFixture();
  for (const pr of [1, 2, 3]) f.enqueue(pr);
  f.trainOn({ refresh_order: true });
  const t = f.next().body.train;
  const ended = f.ok(f.stop(t, "base conflict: #2")).train;
  assert.equal(ended.state, "void");
  assert.deepEqual(states(f), { 1: "waiting", 2: "waiting", 3: "waiting" }, "no cancel: #2 stays in the queue");
  assert.equal(f.events("train_removed").length, 0);
  f.ok(f.run({ op: "conflict", ...f.id("merge", 2), conflicting: true }));
  const next = f.next().body.train;
  assert.deepEqual(
    next.members.map((m) => m.pr),
    [1, 3],
    "the flagged entry does not join and does not end the formation",
  );
  f.ok(f.stop(next, "runner down"));
  // A new head replaces the flagged entry in place: it keeps its id and joins the next train.
  const newHead = "e".repeat(40);
  f.review(2, newHead);
  const before = f.list().entries.find((e) => e.pr === 2).id;
  const refreshed = f.ok(f.run({ op: "enqueue", ...f.id("merge", 2, newHead) }, "author-2"));
  assert.deepEqual([refreshed.id, refreshed.head, refreshed.conflicting], [before, newHead, undefined]);
  assert.deepEqual(
    f.next().body.train.members.map((m) => m.pr),
    [1, 2, 3],
    "the new head clears the flag",
  );
});

test("case 4, refresh_order off: a conflict removes the member; with only flagged entries next waits", () => {
  const f = trainFixture();
  for (const pr of [1, 2]) f.enqueue(pr);
  f.trainOn();
  const t = f.next().body.train;
  f.ok(f.stop(t, "conflicts in candidate: #1"));
  assert.deepEqual(states(f), { 2: "waiting" });
  const g = trainFixture();
  g.enqueue(1);
  g.trainOn({ refresh_order: true });
  g.ok(g.run({ op: "conflict", ...g.id("merge", 1), conflicting: true }));
  const wait = g.next();
  assert.deepEqual([wait.status, wait.body.error.code], [409, "queue_wait"]);
});

test("case 5: a hold stops formation and each check; the gate may finish; the landing waits for the end", () => {
  const { f, t: built, cand } = testing([1, 2]);
  f.ok(f.admin({ op: "hold", kind: "merge", hold: true, reason: "freeze" }));
  let t = f.ok(f.result(built, cand, 1, "green")).train;
  assert.equal(f.check(t, t.members[0]).body.error.code, "merge_hold");
  f.ok(f.admin({ op: "hold", kind: "merge", hold: false, reason: "thaw" }));
  t = f.landAll(t);
  assert.equal(t.state, "landed");
  const g = trainFixture();
  g.enqueue(9);
  g.trainOn();
  g.ok(g.admin({ op: "hold", kind: "merge", hold: true, reason: "freeze" }));
  assert.equal(g.next().body.error.code, "merge_hold");
});

test("case 6 and 13: a stop after a land is stopped; merge commit unknown removes that member", () => {
  const { f, t: built, cand } = testing([1, 2, 3]);
  let t = f.ok(f.result(built, cand, 1, "green")).train;
  t = f.ok(f.land(t, t.members[0], sha(800))).train;
  const ended = f.ok(f.stop(t, "merge commit unknown: #2")).train;
  assert.equal(ended.state, "stopped");
  assert.deepEqual(states(f), { 3: "waiting" }, "#2 merged on GitHub: its entry leaves the queue");
  const g = testing([4, 5]);
  assert.equal(g.f.ok(g.f.stop(g.t, "merge commit unknown: #4")).train.state, "void", "before a land: void");
});

test("case 9: an expired train lease goes to the next caller; the train stays", () => {
  const { f, t } = testing([1, 2]);
  assert.equal(f.next("other").body.error.code, "lease_held");
  f.at(T0 + 16 * MIN);
  const taken = f.next("other");
  assert.equal(taken.status, 201);
  assert.equal(taken.body.train.id, t.id);
  assert.notEqual(taken.body.train.lease_id, t.lease_id);
  assert.equal(f.land(t, t.members[0], sha(9)).body.error.code, "not_holder", "the old lease id is dead");
  assert.equal(f.events("train_taken").length, 1);
});

test("case 12: a solo path stops the train, marks that member solo, and it forms a train of one", () => {
  const f = trainFixture();
  for (const pr of [1, 2]) f.enqueue(pr);
  f.trainOn();
  const t = f.next().body.train;
  assert.equal(f.ok(f.stop(t, "solo path: #1")).train.state, "void");
  assert.equal(f.list().entries.find((e) => e.pr === 1).solo, true);
  assert.deepEqual(
    f.next().body.train.members.map((m) => m.pr),
    [1],
  );
});

test("train_stop: the coordinator and an admin can stop; a worker without the lease cannot; an own cancel is refused", () => {
  const { f, t } = testing([1, 2]);
  assert.equal(f.stop(t, "no", false).status, 403);
  const cancel = f.run({ op: "cancel", ...f.id("merge", 1) }, "author-1");
  assert.deepEqual([cancel.status, cancel.body.error.code], [409, "train_state"]);
  const coordinator = f.run(
    { op: "train_stop", kind: "merge", base: "main", train: t.id, reason: "runner down" },
    "lead",
    "worker",
    true,
  );
  assert.equal(coordinator.body.train.state, "void");
  assert.equal(f.audit.entries({ op: "train_stop" }, f.now()).length, 1, "a stop has an audit line");
});

test("a fix-hold entry passes the red-main hold as a gated train of one", () => {
  const f = trainFixture();
  f.enqueue(1);
  f.enqueue(2);
  f.trainOn();
  f.ok(f.ci({ op: "main_result", kind: "merge", base: "main", head: sha(1), run: 3, result: "red" }));
  assert.equal(f.next().body.error.code, "merge_hold");
  f.ok(f.admin({ op: "priority", ...f.id("merge", 2), priority: "fix-hold", reason: "fixes main" }));
  let t = f.next().body.train;
  assert.deepEqual(
    t.members.map((m) => m.pr),
    [2],
    "the fix goes alone",
  );
  t = f.ok(f.build(t, 1, sha(1))).train;
  t = f.ok(f.result(t, t.candidates[0].commit, 4, "green")).train;
  assert.equal(f.ok(f.check(t, t.members[0])).train.state, "green", "the fix lands only after its gate");
});

test("an admin priority on a member is refused; a dependency enqueued after formation keeps the state restorable", () => {
  const f = trainFixture();
  f.enqueue(5, { after: [9] });
  f.enqueue(6);
  f.trainOn();
  const t = f.next().body.train;
  assert.deepEqual(
    t.members.map((m) => m.pr),
    [5, 6],
  );
  const priority = f.admin({ op: "priority", ...f.id("merge", 5), priority: "fix-hold", reason: "fix" });
  assert.deepEqual([priority.status, priority.body.error.code], [409, "train_state"]);
  f.enqueue(9);
  assert.doesNotThrow(() => parseWorkflowState(exportWorkflow(f.store), f.now()));
});

test("the gate timeout rows stay within the snapshot cap: a 17th base drops the oldest row", () => {
  const { f } = testing([1, 2]);
  const state = f.stored();
  state.train.timeouts = Array.from({ length: 16 }, (_, n) => ({ base: `old-${n}`, count: 1 }));
  f.write(state);
  f.at(T0 + 60 * MIN);
  tick(f);
  const rows = f.stored().train.timeouts;
  assert.equal(rows.length, 16);
  assert.deepEqual([rows[0].base, rows[15].base], ["old-1", "main"], "the oldest row went, the new base is last");
  parseWorkflowState(exportWorkflow(f.store), f.now());
});
