// Merge order by dependency of NeoTech/agent-swarm#186, tested on local SQLite with a broker clock and no GitHub facts.

import { test } from "node:test";
import assert from "node:assert/strict";
import { MessageLog } from "../dist/log.js";
import { WorkflowDesk } from "../dist/workflow_desk.js";
import { parseWorkflow } from "../dist/workflow_rules.js";
import { dependencyRefusal, waitsFor } from "../dist/queue_order.js";
import { storage } from "./support/sqlite.mjs";

const T0 = Date.UTC(2026, 11, 1, 12);
const CHANNEL = "example/repo";
const HEAD = "a".repeat(40);
const caller = (agent, role = "worker") => ({ agent, role, actor: agent, limits: null });

function fixture() {
  const store = storage();
  const desk = new WorkflowDesk(store, new MessageLog(store));
  const run = (input, agent = "agent-a", role = "worker") => desk.run(CHANNEL, input, caller(agent, role), T0);
  const enqueue = (pr, extra = {}, agent = "agent-a") =>
    run({ op: "enqueue", kind: "merge", pr, head: HEAD, base: "main", ...extra }, agent);
  const next = (agent = "agent-a", extra = {}) => run({ op: "next", kind: "merge", base: "main", ...extra }, agent);
  const release = (entry, agent = "agent-a") =>
    run(
      { op: "release", kind: "merge", pr: entry.pr, head: entry.head, base: entry.base, lease_id: entry.lease_id },
      agent,
    );
  const entries = () => run({ op: "list", kind: "merge" }).body.entries;
  return { desk, run, enqueue, next, release, entries };
}
function good(answer) {
  assert.ok(answer.status >= 200 && answer.status < 300, JSON.stringify(answer.body));
  return answer.body;
}

test("a child entry waits for its parent PR; the next eligible entry is served first", () => {
  const f = fixture();
  good(f.enqueue(20, { after: [10] }));
  good(f.enqueue(10));
  good(f.enqueue(30));
  const child = f.entries().find((e) => e.pr === 20);
  assert.deepEqual(child.after, [10]);
  assert.deepEqual(child.waits_for, [10]);
  // PR 20 is first in line, but it waits for PR 10.
  const first = good(f.next());
  assert.equal(first.pr, 10);
  // One merge lease for each base: nothing else is served while PR 10 is active.
  assert.equal(f.next("agent-b").body.error.code, "lease_held");
  assert.deepEqual(f.entries().find((e) => e.pr === 20).waits_for, [10], "an active parent still blocks");
  good(f.release(first));
  assert.deepEqual(f.entries().find((e) => e.pr === 20).waits_for, []);
  const second = good(f.next());
  assert.equal(second.pr, 20, "the child is first in line again after its parent left the queue");
});

test("a dependency that is not in the queue counts as satisfied", () => {
  const f = fixture();
  good(f.enqueue(20, { after: [10, 11] }));
  assert.deepEqual(f.entries()[0].waits_for, []);
  assert.equal(good(f.next()).pr, 20);
});

test("a dependency that enters the queue later blocks the waiting child", () => {
  const f = fixture();
  good(f.enqueue(20, { after: [10] }));
  good(f.enqueue(10));
  assert.equal(good(f.next()).pr, 10);
});

test("each entry that waits gives queue_wait, not a merge hold", () => {
  const f = fixture();
  good(f.run({ op: "enqueue", kind: "merge", pr: 10, head: HEAD, base: "release" }));
  good(f.enqueue(20, { after: [10] }));
  const answer = f.next();
  assert.equal(answer.status, 409);
  assert.equal(answer.body.error.code, "queue_wait");
});

test("self-dependency and cycles are refused with 400 and add no entry", () => {
  const f = fixture();
  const self = f.enqueue(10, { after: [10] });
  assert.equal(self.status, 400);
  assert.equal(self.body.error.code, "bad_dependency");
  good(f.enqueue(10, { after: [30] }));
  good(f.enqueue(20, { after: [10] }));
  const cycle = f.enqueue(30, { after: [20] });
  assert.equal(cycle.status, 400);
  assert.equal(cycle.body.error.code, "bad_dependency");
  assert.deepEqual(
    f.entries().map((e) => e.pr),
    [10, 20],
  );
  good(f.enqueue(30));
});

test("entries without after are served FIFO and show no new field", () => {
  const f = fixture();
  good(f.enqueue(10));
  good(f.enqueue(20));
  for (const entry of f.entries()) {
    assert.equal("after" in entry, false);
    assert.equal("waits_for" in entry, false);
  }
  assert.equal(good(f.next()).pr, 10);
});

test("an entry stored before #186 has no after and is served in its old place", () => {
  const store = storage();
  const old = { kind: "merge", key: "merge:main", pr: 7, head: HEAD, base: "main", host: "", agent: "agent-a" };
  const state = {
    entries: [{ ...old, id: 1, state: "waiting", priority: "normal", enqueued_at: T0 }],
    serial: 1,
    rules: { review_limit: 2, host_limit: 1, agent_limit: 32 },
    manual: null,
  };
  store.sql.exec("CREATE TABLE IF NOT EXISTS workflow_state (id INTEGER PRIMARY KEY, body TEXT NOT NULL)");
  store.sql.exec("INSERT INTO workflow_state VALUES (1, ?)", JSON.stringify(state));
  const desk = new WorkflowDesk(store, new MessageLog(store));
  const run = (input) => desk.run(CHANNEL, input, caller("agent-a"), T0);
  good(run({ op: "enqueue", kind: "merge", pr: 8, head: HEAD, base: "main", after: [7] }));
  const listed = good(run({ op: "list", kind: "merge" })).entries;
  assert.equal("waits_for" in listed[0], false);
  assert.deepEqual(listed[1].waits_for, [7]);
  assert.deepEqual(desk.snapshot().entries[1].waits_for, [7], "the console data has waits_for too");
  assert.equal(good(run({ op: "next", kind: "merge", base: "main" })).pr, 7);
});

/** Give PR `pr` the admin priority fix-hold, and set or clear the channel hold, as an admin. */
function admin(f, pr, hold) {
  if (pr !== null)
    good(
      f.run(
        {
          op: "priority",
          kind: "merge",
          pr,
          head: HEAD,
          base: "main",
          priority: "fix-hold",
          reason: "fix for red main",
        },
        "admin",
        "admin",
      ),
    );
  if (hold !== null) good(f.run({ op: "hold", kind: "merge", hold, reason: "main is red" }, "admin", "admin"));
}

test("under a hold, a fix-hold entry is not blocked by a dependency that the hold stops", () => {
  const f = fixture();
  good(f.enqueue(10));
  good(f.enqueue(20, { after: [10] }));
  admin(f, 20, true);
  assert.deepEqual(f.entries().find((e) => e.pr === 20).waits_for, []);
  assert.equal(good(f.next()).pr, 20, "the fix merges during the hold");
});

test("under a hold, a fix-hold dependency still blocks a fix-hold child", () => {
  const f = fixture();
  good(f.enqueue(10));
  good(f.enqueue(20, { after: [10] }));
  admin(f, 10, null);
  admin(f, 20, true);
  assert.deepEqual(f.entries().find((e) => e.pr === 20).waits_for, [10]);
  assert.equal(good(f.next()).pr, 10);
});

test("without a hold, a fix-hold child still waits for its normal parent", () => {
  const f = fixture();
  good(f.enqueue(10));
  good(f.enqueue(20, { after: [10] }));
  admin(f, 20, null);
  assert.deepEqual(f.entries().find((e) => e.pr === 20).waits_for, [10]);
  assert.equal(good(f.next()).pr, 10);
  admin(f, null, true);
  admin(f, null, false);
  assert.deepEqual(f.entries().find((e) => e.pr === 20).waits_for, [10], "a cleared hold changes nothing");
});

test("a dependency that is cancelled is noted on the child as left_unmerged", () => {
  const f = fixture();
  good(f.enqueue(10));
  good(f.enqueue(20, { after: [10, 11] }));
  good(f.run({ op: "cancel", kind: "merge", pr: 10, head: HEAD, base: "main" }));
  const taken = good(f.next());
  assert.equal(taken.pr, 20);
  assert.deepEqual(taken.left_unmerged, [10], "the agent checks on GitHub that PR 10 merged");
});

test("a released dependency gives no note", () => {
  const f = fixture();
  good(f.enqueue(10));
  good(f.enqueue(20, { after: [10] }));
  good(f.release(good(f.next())));
  assert.equal("left_unmerged" in good(f.next()), false);
});

test("a dependency that expires is noted on the child, and queue_taken carries the note", () => {
  const f = fixture();
  good(f.enqueue(10));
  good(f.enqueue(20, { after: [10] }));
  good(f.next());
  const later = T0 + 11 * 60_000; // past the ten minute hard limit of a merge lease
  const taken = f.desk.run(CHANNEL, { op: "next", kind: "merge", base: "main" }, caller("agent-b"), later);
  assert.equal(taken.body.pr, 20);
  assert.deepEqual(taken.body.left_unmerged, [10]);
  const names = taken.messages.map((m) => m.event);
  assert.ok(names.includes("queue_expired"));
  const event = taken.messages.find((m) => m.event === "queue_taken");
  assert.deepEqual(JSON.parse(event.body).left_unmerged, [10], "the event body has left_unmerged");
});

test("a dependency that was queued again, merged and released clears the note", () => {
  const f = fixture();
  good(f.enqueue(10));
  good(f.enqueue(20, { after: [10] }));
  good(f.enqueue(30, { after: [10, 11] }));
  good(f.run({ op: "cancel", kind: "merge", pr: 10, head: HEAD, base: "main" }));
  assert.deepEqual(f.entries().find((e) => e.pr === 20).left_unmerged, [10]);
  good(f.enqueue(10));
  good(f.release(good(f.next())));
  for (const pr of [20, 30]) assert.equal("left_unmerged" in f.entries().find((e) => e.pr === pr), false);
  assert.equal("left_unmerged" in good(f.next()), false);
});

test("the parser takes after only on a merge enqueue with distinct PR numbers", () => {
  const base = { op: "enqueue", kind: "merge", pr: 2, head: HEAD, base: "main" };
  assert.ok(parseWorkflow(JSON.stringify({ ...base, after: [1, 3] })).ok);
  for (const after of [[], [1, 1], [0], [1.5], ["1"], 1, Array.from({ length: 17 }, (_, n) => n + 3)])
    assert.equal(parseWorkflow(JSON.stringify({ ...base, after })).ok, false, JSON.stringify(after));
  assert.equal(parseWorkflow(JSON.stringify({ ...base, kind: "review", host: "h", after: [1] })).ok, false);
  assert.equal(parseWorkflow(JSON.stringify({ op: "next", kind: "merge", after: [1] })).ok, false);
});

test("the order helpers ignore review entries", () => {
  const entries = [
    { kind: "review", pr: 1 },
    { kind: "merge", pr: 2, after: [1] },
  ];
  assert.deepEqual(waitsFor(entries, entries[1]), []);
  assert.equal(dependencyRefusal([{ kind: "review", pr: 1, after: [2] }], 2, [1]), null);
});
