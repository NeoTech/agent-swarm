// The queue limits of NeoTech/agent-swarm#334: a separate entry limit for each kind, set by `queue rules`; a missed review reservation ends; an admin cancels the entry of a different agent. Local SQLite, broker clock, no GitHub.

import { test } from "node:test";
import assert from "node:assert/strict";
import { MessageLog } from "../dist/log.js";
import { AuditLog } from "../dist/audit.js";
import { WorkflowDesk } from "../dist/workflow_desk.js";
import { parseWorkflow } from "../dist/workflow_rules.js";
import { exportWorkflow, parseWorkflowState, workflowIsEmpty } from "../dist/backup_workflow.js";
import { DEFAULT_MERGE_QUEUE_MAX, DEFAULT_REVIEW_QUEUE_MAX, QUEUE_MAX_CAP } from "../dist/queue_invariants.js";
import { storage } from "./support/sqlite.mjs";

const T0 = Date.UTC(2026, 11, 6, 12);
const MIN = 60_000;
const CHANNEL = "example/repo";
const HEAD = "a".repeat(40);
const caller = (agent, role = "worker") => ({ agent, role, actor: `${agent} (token 0123456789abcdef)`, limits: null });

function fixture() {
  const store = storage();
  const audit = new AuditLog(store);
  const desk = new WorkflowDesk(store, new MessageLog(store), audit);
  let now = T0;
  const run = (input, agent = "agent-a", role = "worker") => desk.run(CHANNEL, input, caller(agent, role), now);
  const id = (kind, pr) => ({ kind, pr, head: HEAD, base: "main" });
  const enqueue = (kind, pr, agent = "agent-a") =>
    run({ op: "enqueue", ...id(kind, pr), ...(kind === "review" ? { host: agent } : {}) }, agent);
  const rules = (fields, role = "admin") =>
    run({ op: "rules", kind: "review", reason: "fleet of 40 agents", ...fields }, "admin-a", role);
  const list = () => good(run({ op: "list", kind: "review" }));
  const audits = () =>
    store.sql
      .exec("SELECT entry FROM audit_entries ORDER BY seq")
      .toArray()
      .map((row) => JSON.parse(String(row.entry)));
  return { store, desk, run, id, enqueue, rules, list, audits, at: (value) => (now = value) };
}
function good(answer) {
  assert.ok(answer.status >= 200 && answer.status < 300, JSON.stringify(answer.body));
  return answer.body;
}
function code(answer) {
  assert.ok(answer.status >= 400, `refusal expected: ${JSON.stringify(answer.body)}`);
  return answer.body.error.code;
}

test("the defaults are 30 review entries and 10 merge entries, each with its own count", () => {
  assert.deepEqual([DEFAULT_REVIEW_QUEUE_MAX, DEFAULT_MERGE_QUEUE_MAX], [30, 10]);
  const f = fixture();
  for (let pr = 1; pr <= 30; pr++) good(f.enqueue("review", pr, `agent-${pr}`));
  const full = f.enqueue("review", 31, "agent-31");
  assert.deepEqual([full.status, code(full)], [413, "queue_full"]);
  assert.match(full.body.error.message, /review queue .*\(30 entries\)/);
  // The incident of #334: a full review queue must not refuse a merge.
  for (let pr = 1; pr <= 10; pr++) assert.equal(f.enqueue("merge", pr).status, 201, `merge ${pr}`);
  const mergeFull = f.enqueue("merge", 11);
  assert.deepEqual([mergeFull.status, code(mergeFull)], [413, "queue_full"]);
  assert.match(mergeFull.body.error.message, /merge queue .*\(10 entries\)/);
  // A full merge queue does not refuse a review either.
  good(f.run({ op: "cancel", ...f.id("review", 30) }, "agent-30"));
  assert.equal(f.enqueue("review", 31, "agent-31").status, 201);
  const { rules } = f.list();
  assert.deepEqual([rules.review_queue_max, rules.merge_queue_max], [30, 10], "list shows the limits in force");
});

test("an admin sets each limit with queue rules, with an audit entry; others cannot", () => {
  const f = fixture();
  for (const role of ["worker", "coordinator", "channel-admin", "reader"])
    assert.equal(code(f.rules({ review_queue_max: 40 }, role)), "forbidden", role);
  const answer = f.rules({ review_queue_max: 2, merge_queue_max: 1 });
  assert.deepEqual([answer.body.review_queue_max, answer.body.merge_queue_max], [2, 1]);
  assert.ok(answer.messages.some((m) => m.event === "queue_rules"));
  assert.equal(typeof answer.auditLine, "string");
  const [entry] = f.audits();
  assert.equal(entry.what, "queue_rules");
  assert.match(entry.target, /review_queue_max 2/);
  assert.match(entry.target, /merge_queue_max 1/);
  assert.equal(entry.why, "fleet of 40 agents");
  good(f.enqueue("review", 1, "agent-1"));
  good(f.enqueue("review", 2, "agent-2"));
  assert.equal(code(f.enqueue("review", 3, "agent-3")), "queue_full");
  good(f.enqueue("merge", 1));
  assert.equal(code(f.enqueue("merge", 2)), "queue_full");
  // A lower limit removes no entry: it only refuses new ones.
  good(f.rules({ review_queue_max: 1 }));
  assert.equal(f.list().entries.filter((e) => e.kind === "review").length, 2);
});

test("each queue limit is a whole number from 1 to QUEUE_MAX_CAP, and only on rules", () => {
  assert.equal(QUEUE_MAX_CAP, 100);
  const parse = (fields) => parseWorkflow(JSON.stringify({ op: "rules", kind: "review", reason: "r", ...fields })).ok;
  for (const key of ["review_queue_max", "merge_queue_max"]) {
    for (const ok of [1, 30, 100]) assert.equal(parse({ [key]: ok }), true, `${key} ${ok}`);
    for (const bad of [0, 101, -1, 2.5, "30", null]) assert.equal(parse({ [key]: bad }), false, `${key} ${bad}`);
    const enqueue = { op: "enqueue", kind: "merge", pr: 1, head: HEAD, base: "main", [key]: 5 };
    assert.equal(parseWorkflow(JSON.stringify(enqueue)).ok, false);
  }
});

test("a reservation that is not taken in its window ends: the broker does not renew it (#334)", () => {
  const f = fixture();
  good(f.rules({ review_limit: 1 }));
  const reserved = good(f.enqueue("review", 5593, "uma-mk"));
  assert.equal(reserved.state, "reserved");
  f.at(T0 + MIN);
  const answer = f.run({ op: "list", kind: "review" });
  const expired = answer.messages.find((m) => m.event === "reservation_expired");
  assert.equal(expired?.to, "uma-mk", "the owner gets a directed event");
  assert.equal(JSON.parse(expired.body).pr, 5593);
  assert.deepEqual(good(answer).entries, [], "the entry left the queue; it is not waiting or reserved again");
  // Many alarm ticks later there is still no entry: no renewal loop.
  for (let tick = 2; tick <= 10; tick++) {
    f.at(T0 + tick * MIN);
    assert.deepEqual(f.list().entries, []);
  }
  // A polling agent learns that its entry is gone: not `queue_wait` (exit 5, "wait"), which would never end.
  const gone = f.run({ op: "next", ...f.id("review", 5593) }, "uma-mk");
  assert.deepEqual([gone.status, code(gone)], [404, "not_queued"]);
  assert.equal(code(f.run({ op: "next", kind: "review" }, "uma-mk")), "not_queued");
  // A live agent enqueues again and gets a new reservation.
  assert.equal(good(f.enqueue("review", 5593, "uma-mk")).state, "reserved");
});

test("a review next without --pr never takes the reservation of a different agent (#334)", () => {
  const f = fixture();
  const reserved = good(f.enqueue("review", 5593, "agent-a"));
  assert.equal(reserved.state, "reserved");
  // Agent B has no entry. Without a PR, only the agent filter of `ownReview` keeps it from the entry of A.
  const other = f.run({ op: "next", kind: "review" }, "agent-b");
  assert.deepEqual([other.status, code(other)], [404, "not_queued"]);
  const entries = f.list().entries;
  assert.deepEqual(
    entries.map((e) => [e.agent, e.state]),
    [["agent-a", "reserved"]],
    "the entry of A is still reserved for A",
  );
  assert.equal(good(f.run({ op: "next", kind: "review" }, "agent-a")).state, "active");
});

test("a missed reservation frees its slot for the next waiting entry", () => {
  const f = fixture();
  good(f.rules({ review_limit: 1 }));
  good(f.enqueue("review", 1, "agent-a"));
  good(f.enqueue("review", 2, "agent-b"));
  f.at(T0 + MIN);
  const entries = f.list().entries;
  assert.deepEqual(
    entries.map((e) => [e.pr, e.state]),
    [[2, "reserved"]],
  );
  // A waiting entry still gives queue_wait: the agent waits for its reservation.
  good(f.enqueue("review", 3, "agent-c"));
  assert.equal(code(f.run({ op: "next", ...f.id("review", 3) }, "agent-c")), "queue_wait");
});

test("an admin cancels the waiting or reserved entry of a different agent, with a reason and an audit entry", () => {
  const f = fixture();
  good(f.rules({ review_limit: 1 }));
  good(f.enqueue("review", 1, "holder"));
  good(f.enqueue("review", 5593, "uma-mk"));
  good(f.enqueue("merge", 7, "uma-mk"));
  const cancel = (kind, pr, fields = {}, as = "admin-a", role = "admin") =>
    f.run({ op: "cancel", ...f.id(kind, pr), agent: "uma-mk", reason: "agent stopped", ...fields }, as, role);
  // Without the admin role the answer is 403, also for the old not_holder path.
  for (const role of ["worker", "coordinator", "channel-admin"])
    assert.equal(code(cancel("review", 5593, {}, "x", role)), "forbidden");
  assert.equal(code(f.run({ op: "cancel", ...f.id("review", 5593) }, "admin-a", "admin")), "not_holder");
  assert.equal(code(cancel("review", 5593, { agent: "someone-else" })), "not_found");
  const answer = cancel("review", 5593);
  assert.equal(good(answer).agent, "uma-mk");
  const event = answer.messages.find((m) => m.event === "queue_cancelled");
  assert.equal(event.to, "uma-mk", "the owner sees the cancel");
  assert.equal(JSON.parse(event.body).reason, "agent stopped");
  assert.match(JSON.parse(event.body).actor, /^admin-a/);
  good(cancel("merge", 7));
  const lines = f.audits().filter((e) => e.what === "queue_cancel");
  assert.equal(lines.length, 2);
  assert.match(lines[0].target, /^review:5593 .* of uma-mk \(waiting\)$/);
  assert.match(lines[1].target, /^merge:main pr 7 .* of uma-mk \(waiting\)$/);
  assert.equal(lines[0].why, "agent stopped");
  assert.deepEqual(
    f.list().entries.map((e) => e.pr),
    [1],
  );
});

test("an admin cancel needs a reason, and it never ends an active lease", () => {
  const f = fixture();
  const lease = good(f.enqueue("review", 9, "worker-1"));
  good(f.run({ op: "next", ...f.id("review", 9) }, "worker-1"));
  assert.equal(lease.state, "reserved");
  const input = { op: "cancel", ...f.id("review", 9), agent: "worker-1" };
  assert.equal(parseWorkflow(JSON.stringify(input)).ok, false, "a reason is needed");
  assert.equal(parseWorkflow(JSON.stringify({ ...input, agent: "Bad Agent!", reason: "r" })).ok, false);
  const active = f.run({ ...input, reason: "stuck" }, "admin-a", "admin");
  assert.equal(code(active), "not_holder");
  assert.match(active.body.error.message, /active/);
  assert.equal(f.list().entries[0].state, "active");
  assert.equal(f.audits().filter((e) => e.what === "queue_cancel").length, 0);
});

test("the limit rules are stored only when set: an old state loads, a snapshot keeps them, restore checks them", () => {
  const f = fixture();
  assert.equal(workflowIsEmpty(f.store), true);
  assert.deepEqual(Object.keys(exportWorkflow(f.store).rules).sort(), ["agent_limit", "host_limit", "review_limit"]);
  good(f.rules({ merge_queue_max: 12 }));
  const stored = exportWorkflow(f.store);
  assert.deepEqual(stored.rules, { review_limit: 2, host_limit: 1, agent_limit: 32, merge_queue_max: 12 });
  assert.equal(workflowIsEmpty(f.store), false, "a limit that is set is queue state for a restore");
  const exported = T0 + 1;
  parseWorkflowState(stored, exported);
  for (const bad of [0, 101, 2.5])
    assert.throws(
      () => parseWorkflowState({ ...stored, rules: { ...stored.rules, review_queue_max: bad } }, exported),
      /invalid channel backup/,
    );
});

test("a snapshot can hold more than 10 entries of one kind, up to the cap of each kind", () => {
  const f = fixture();
  for (let pr = 1; pr <= 25; pr++) good(f.enqueue("review", pr, `agent-${pr}`));
  for (let pr = 1; pr <= 10; pr++) good(f.enqueue("merge", pr));
  const state = exportWorkflow(f.store);
  assert.equal(state.entries.length, 35);
  parseWorkflowState(state, T0 + 1);
  const many = { ...state, entries: [...state.entries] };
  const merge = state.entries.find((e) => e.kind === "merge");
  for (let pr = 11; pr <= QUEUE_MAX_CAP + 1; pr++)
    many.entries.push({ ...merge, id: state.serial + pr, pr, key: "merge:main" });
  many.serial = state.serial + QUEUE_MAX_CAP + 1;
  assert.throws(() => parseWorkflowState(many, T0 + 1), /invalid channel backup/);
});
