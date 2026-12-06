// The refresh order of NeoTech/agent-swarm#352: an optional channel rule; a conflicting PR at the front of the merge queue gets one directed order, a fallback to `all`, a skip, and keeps its place on the new head. Local SQLite, broker clock, no GitHub.

import { test } from "node:test";
import assert from "node:assert/strict";
import { MessageLog } from "../dist/log.js";
import { AuditLog } from "../dist/audit.js";
import { WorkflowDesk } from "../dist/workflow_desk.js";
import { parseWorkflow } from "../dist/workflow_rules.js";
import { exportWorkflow, parseWorkflowState, workflowIsEmpty } from "../dist/backup_workflow.js";
import { storage } from "./support/sqlite.mjs";

const T0 = Date.UTC(2026, 11, 6, 12);
const MIN = 60_000;
const HEAD = "a".repeat(40);
const HEAD2 = "b".repeat(40);
const caller = (agent, role = "worker") => ({ agent, role, actor: `${agent} (token 0123456789abcdef)`, limits: null });

function fixture(on = true) {
  const store = storage();
  const desk = new WorkflowDesk(store, new MessageLog(store), new AuditLog(store));
  let now = T0;
  const run = (input, agent = "agent-a", role = "worker") => desk.run("example/repo", input, caller(agent, role), now);
  const id = (pr, head = HEAD) => ({ kind: "merge", pr, head, base: "main" });
  const f = {
    store,
    desk,
    run,
    id,
    at: (value) => (now = value),
    enqueue: (pr, agent, head = HEAD) => run({ op: "enqueue", ...id(pr, head) }, agent),
    conflict: (pr, conflicting = true, agent = "merger-a", head = HEAD) =>
      run({ op: "conflict", ...id(pr, head), conflicting }, agent),
    ack: (pr, agent) => run({ op: "refresh_ack", ...id(pr) }, agent),
    tick: () => run({ op: "list", kind: "review" }, "coor-broker"),
    list: () => good(run({ op: "list", kind: "review" })).entries,
  };
  if (on) good(run({ op: "rules", kind: "review", reason: "queue refresh", refresh_order: true }, "admin-a", "admin"));
  return f;
}
function good(answer) {
  assert.ok(answer.status >= 200 && answer.status < 300, JSON.stringify(answer.body));
  return answer.body;
}
const orders = (answer) => answer.messages.filter((m) => m.event === "refresh_order");

test("the rule is off by default: a conflict report is refused and nothing is ordered", () => {
  const f = fixture(false);
  good(f.enqueue(10, "owner-a"));
  const answer = f.conflict(10);
  assert.equal(answer.status, 409);
  assert.equal(answer.body.error.code, "rule_off");
  f.at(T0 + 30 * MIN);
  assert.equal(orders(f.tick()).length, 0);
  assert.equal(f.list()[0].conflicting, undefined);
  assert.equal(good(f.run({ op: "list", kind: "review" })).rules.refresh_order, undefined);
});

test("only an admin sets the rule, and the answer and the audit show it", () => {
  const f = fixture(false);
  const refused = f.run({ op: "rules", kind: "review", reason: "r", refresh_order: true }, "agent-a", "worker");
  assert.equal(refused.status, 403);
  const answer = f.run({ op: "rules", kind: "review", reason: "r", refresh_order: true }, "admin-a", "admin");
  assert.equal(good(answer).refresh_order, true);
  assert.match(answer.auditLine, /refresh_order true/);
  good(f.run({ op: "rules", kind: "review", reason: "r", refresh_order: false }, "admin-a", "admin"));
  assert.equal(f.run({ op: "list", kind: "review" }).body.rules.refresh_order, undefined);
});

test("a conflicting front entry gets one directed order at once, once for each head", () => {
  const f = fixture();
  good(f.enqueue(10, "owner-a"));
  const first = f.conflict(10);
  good(first);
  const [order] = orders(first);
  assert.equal(order.to, "owner-a");
  const body = JSON.parse(order.body);
  assert.deepEqual([body.pr, body.head, body.order], [10, HEAD, `ORDER refresh #10 ${HEAD}`]);
  // A repeated report and many ticks send no second order to the owner.
  assert.equal(orders(f.conflict(10)).length, 0);
  f.at(T0 + 5 * MIN);
  assert.equal(orders(f.tick()).length, 0);
  assert.equal(orders(f.conflict(10)).length, 0);
});

test("an entry that is not at the front gets no order until it is", () => {
  const f = fixture();
  good(f.enqueue(10, "owner-a"));
  good(f.enqueue(11, "owner-b"));
  assert.equal(orders(f.conflict(11)).length, 0);
  // The front entry leaves: the order for #11 follows in the same call.
  const left = f.run({ op: "cancel", ...f.id(10) }, "owner-a");
  assert.equal(orders(left).length, 1);
  assert.equal(orders(left)[0].to, "owner-b");
});

test("without an ACK in 10 minutes the broker sends one free task to all, once", () => {
  const f = fixture();
  good(f.enqueue(10, "owner-a"));
  good(f.conflict(10));
  f.at(T0 + 10 * MIN - 1);
  assert.equal(orders(f.tick()).length, 0);
  f.at(T0 + 10 * MIN);
  const [fallback] = orders(f.tick());
  assert.equal(fallback.to, "all");
  assert.equal(JSON.parse(fallback.body).order, `ORDER refresh #10 ${HEAD}`);
  f.at(T0 + 40 * MIN);
  assert.equal(orders(f.tick()).length, 0);
});

test("an ACK stops the fallback; the alarm wants the fallback time while it waits", () => {
  const f = fixture();
  good(f.enqueue(10, "owner-a"));
  good(f.conflict(10));
  const wanted = f.desk.nextExpiry();
  assert.ok(wanted !== null && wanted <= T0 + 10 * MIN, "the alarm is due by the fallback time");
  const ack = f.ack(10, "owner-a");
  good(ack);
  assert.ok(ack.messages.some((m) => m.event === "refresh_ack"));
  f.at(T0 + 20 * MIN);
  assert.equal(orders(f.tick()).length, 0);
});

test("the merger skips the conflicting entry and takes the next one", () => {
  const f = fixture();
  good(f.enqueue(10, "owner-a"));
  good(f.enqueue(11, "owner-b"));
  good(f.conflict(10));
  assert.equal(good(f.run({ op: "next", kind: "merge" }, "merger-a")).pr, 11);
});

test("when only the conflicting entry is left, next says to wait for the refresh", () => {
  const f = fixture();
  good(f.enqueue(10, "owner-a"));
  good(f.conflict(10));
  const answer = f.run({ op: "next", kind: "merge" }, "merger-a");
  assert.equal(answer.status, 409);
  assert.equal(answer.body.error.code, "queue_wait");
  assert.match(answer.body.error.message, /refresh/);
});

test("the rule off changes nothing: entries are served in order", () => {
  const f = fixture(false);
  good(f.enqueue(10, "owner-a"));
  good(f.enqueue(11, "owner-b"));
  assert.equal(good(f.run({ op: "next", kind: "merge" }, "merger-a")).pr, 10);
});

test("the refreshed head keeps the place at the front and has a new order state", () => {
  const f = fixture();
  good(f.enqueue(10, "owner-a"));
  good(f.enqueue(11, "owner-b"));
  const old = f.list()[0];
  good(f.conflict(10));
  const answer = f.enqueue(10, "owner-a", HEAD2);
  assert.equal(good(answer).id, old.id);
  assert.ok(answer.messages.some((m) => m.event === "queue_refreshed"));
  const [front, second] = f.list();
  assert.deepEqual(
    [front.pr, front.head, front.conflicting, front.refresh_ordered_at],
    [10, HEAD2, undefined, undefined],
  );
  assert.equal(second.pr, 11);
  // The next conflict on the new head is a new order.
  assert.equal(orders(f.conflict(10, true, "merger-a", HEAD2)).length, 1);
  // The old head is gone: a report for it finds no entry.
  assert.equal(f.conflict(10).status, 404);
});

test("conflicting false clears the skip but sends no second order for that head", () => {
  const f = fixture();
  good(f.enqueue(10, "owner-a"));
  good(f.conflict(10));
  assert.equal(orders(f.conflict(10, false)).length, 0);
  assert.equal(good(f.run({ op: "next", kind: "merge" }, "merger-a")).pr, 10);
});

test("the parser accepts the new fields only where they belong", () => {
  const parse = (o) => parseWorkflow(JSON.stringify(o)).ok;
  const id = { kind: "merge", pr: 1, head: HEAD, base: "main" };
  assert.equal(parse({ op: "conflict", ...id, conflicting: true }), true);
  assert.equal(parse({ op: "conflict", ...id }), false);
  assert.equal(parse({ op: "conflict", ...id, conflicting: "yes" }), false);
  assert.equal(parse({ op: "conflict", ...id, conflicting: true, kind: "review" }), false);
  assert.equal(parse({ op: "refresh_ack", ...id }), true);
  assert.equal(parse({ op: "refresh_ack", ...id, conflicting: true }), false);
  assert.equal(parse({ op: "rules", kind: "review", reason: "r", refresh_order: true }), true);
  assert.equal(parse({ op: "rules", kind: "review", reason: "r", refresh_order: "on" }), false);
  assert.equal(parse({ op: "enqueue", ...id, conflicting: true }), false);
});

test("a backup keeps the rule and the order state", () => {
  const f = fixture();
  assert.equal(workflowIsEmpty(f.store), false);
  good(f.enqueue(10, "owner-a"));
  good(f.conflict(10));
  const exported = exportWorkflow(f.store);
  const parsed = parseWorkflowState(JSON.parse(JSON.stringify(exported)), T0 + MIN);
  assert.equal(parsed.rules.refresh_order, true);
  assert.equal(parsed.entries[0].conflicting, true);
  assert.equal(parsed.entries[0].refresh_ordered_at, T0);
});

// Review of PR 356, finding 1: an entry that leaves `waiting` loses its order state, so the backup round trip works.
const ruleOff = { op: "rules", kind: "review", reason: "r", refresh_order: false };
for (const [name, after] of [
  ["conflicting false", (f) => good(f.conflict(10, false))],
  ["the rule off", (f) => good(f.run(ruleOff, "admin-a", "admin"))],
]) {
  test(`a conflicting entry taken by next after ${name} survives a backup round trip`, () => {
    const f = fixture();
    good(f.enqueue(10, "owner-a"));
    good(f.conflict(10));
    after(f);
    const taken = good(f.run({ op: "next", kind: "merge" }, "merger-a"));
    assert.equal(taken.pr, 10);
    assert.deepEqual([taken.conflicting, taken.refresh_ordered_at], [undefined, undefined]);
    const parsed = parseWorkflowState(JSON.parse(JSON.stringify(exportWorkflow(f.store))), T0 + MIN);
    assert.equal(parsed.entries[0].state, "active");
  });
}

// Review of PR 356, finding 2: an ordered entry that lost the front does not set the alarm in the past.
test("an ordered entry passed by a fix-hold entry wants no alarm until it is first again", () => {
  const f = fixture();
  good(f.enqueue(10, "owner-a"));
  good(f.enqueue(11, "owner-b"));
  good(f.conflict(10));
  const fix = { op: "priority", ...f.id(11), priority: "fix-hold", reason: "fix" };
  good(f.run(fix, "admin-a", "admin"));
  f.at(T0 + 30 * MIN);
  assert.equal(orders(f.tick()).length, 0);
  const wanted = f.desk.nextExpiry();
  assert.ok(wanted === null || wanted >= T0 + 30 * MIN, `alarm in the past: ${wanted}`);
  // #11 leaves the queue: #10 is first again and its fallback goes out in the same transaction.
  const cancel = f.run({ op: "cancel", ...f.id(11) }, "owner-b");
  good(cancel);
  assert.deepEqual(
    orders(cancel).map((m) => m.to),
    ["all"],
  );
});

// Review of PR 356, finding 4: a conflicting entry that is not first takes a new head in place.
test("an owner that refreshes before the entry is first keeps the place", () => {
  const f = fixture();
  good(f.enqueue(10, "owner-a"));
  good(f.enqueue(11, "owner-b"));
  const old = f.list()[1];
  good(f.conflict(11));
  assert.equal(good(f.enqueue(11, "owner-b", HEAD2)).id, old.id);
  assert.deepEqual([f.list()[1].head, f.list()[1].conflicting], [HEAD2, undefined]);
});

// Review of PR 356, finding 5: only the agent of the entry ACKs its order.
test("an ACK from a different agent is refused and the fallback still goes out", () => {
  const f = fixture();
  good(f.enqueue(10, "owner-a"));
  good(f.conflict(10));
  const answer = f.ack(10, "other-a");
  assert.equal(answer.status, 403);
  assert.equal(answer.body.error.code, "not_holder");
  f.at(T0 + 10 * MIN);
  assert.equal(orders(f.tick()).length, 1);
});
