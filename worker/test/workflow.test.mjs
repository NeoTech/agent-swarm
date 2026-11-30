// Review and merge queue rules of NeoTech/agent-swarm#82, tested on local SQLite with a broker clock and verified GitHub projections.

import { test } from "node:test";
import assert from "node:assert/strict";
import { MessageLog } from "../dist/log.js";
import { WorkflowDesk } from "../dist/workflow_desk.js";
import { parseWorkflow } from "../dist/workflow_rules.js";
import { storage } from "./support/sqlite.mjs";

const T0 = Date.UTC(2026, 10, 30, 12);
const MIN = 60_000;
const CHANNEL = "example/repo";
const HEAD = "a".repeat(40);
const OTHER_HEAD = "b".repeat(40);
const caller = (agent, role = "worker") => ({ agent, role, actor: agent, limits: null });

function fixture() {
  const store = storage();
  const log = new MessageLog(store);
  const desk = new WorkflowDesk(store, log);
  const facts = { mode: "github", pulls: new Map(), holds: [] };
  let now = T0;
  function run(input, agent = "agent-a", role = "worker") {
    return desk.run(CHANNEL, input, caller(agent, role), now, facts);
  }
  function pull(pr, extra = {}) {
    facts.pulls.set(pr, { head: HEAD, base: "main", open: true, changes: false, fixes: [], ...extra });
  }
  function enqueue(pr, agent = "agent-a", kind = "review", extra = {}) {
    if (!facts.pulls.has(pr)) pull(pr);
    return run({ op: "enqueue", kind, pr, head: HEAD, base: "main", host: agent, ...extra }, agent);
  }
  function next(pr, agent = "agent-a", kind = "review") {
    return run({ op: "next", kind, pr, head: HEAD, base: "main" }, agent);
  }
  function entries() {
    const answer = run({ op: "list", kind: "review" });
    assert.equal(answer.status, 200);
    return answer.body.entries;
  }
  function identity(entry, op = "check") {
    return { op, kind: entry.kind, pr: entry.pr, head: entry.head, base: entry.base, lease_id: entry.lease_id };
  }
  return { store, log, desk, facts, run, pull, enqueue, next, entries, identity, at: (value) => (now = value) };
}

function good(answer) {
  assert.ok(answer.status >= 200 && answer.status < 300, JSON.stringify(answer.body));
  return answer.body;
}
function refused(answer) {
  assert.ok(answer.status >= 400, "the operation must be refused");
}

test("two PRs can be reviewed together, but a third waits for a channel slot", () => {
  const f = fixture();
  good(f.enqueue(1));
  const first = good(f.next(1));
  good(f.enqueue(2, "agent-b"));
  const second = good(f.next(2, "agent-b"));
  assert.equal(first.state, "active");
  assert.equal(second.state, "active");
  assert.notEqual(first.lease_id, second.lease_id);
  good(f.enqueue(3, "agent-c"));
  refused(f.next(3, "agent-c"));
  assert.equal(f.entries().find((entry) => entry.pr === 3).state, "waiting");
});

test("a host has one review slot even when the agents differ", () => {
  const f = fixture();
  good(f.enqueue(1, "agent-a", "review", { host: "build-host" }));
  good(f.next(1));
  good(f.enqueue(2, "agent-b", "review", { host: "build-host" }));
  refused(f.next(2, "agent-b"));
  good(f.enqueue(3, "agent-c", "review", { host: "other-host" }));
  good(f.next(3, "agent-c"));
  assert.equal(f.entries().filter((entry) => entry.state === "active").length, 2);
});

test("a released review reserves the next FIFO entry and logs a directed ready event", () => {
  const f = fixture();
  good(f.run({ op: "rules", kind: "review", review_limit: 1 }, "admin", "admin"));
  good(f.enqueue(1));
  const first = good(f.next(1));
  good(f.enqueue(2, "agent-b"));
  good(f.enqueue(3, "agent-c"));
  const answer = f.run(f.identity(first, "release"));
  good(answer);
  assert.ok(
    answer.messages.some(
      (message) => message.kind === "event" && message.event === "review_ready" && message.to === "agent-b",
    ),
  );
  const queued = f.entries();
  assert.equal(queued.find((entry) => entry.pr === 2).state, "reserved");
  assert.equal(queued.find((entry) => entry.pr === 3).state, "waiting");
  refused(f.next(3, "agent-c"));
  good(f.next(2, "agent-b"));
});

test("a reservation times out so an absent agent cannot keep the slot", () => {
  const f = fixture();
  good(f.run({ op: "rules", kind: "review", review_limit: 1 }, "admin", "admin"));
  good(f.enqueue(1));
  good(f.enqueue(2, "agent-b"));
  f.at(T0 + MIN);
  const entries = f.entries();
  assert.equal(entries.find((entry) => entry.pr === 2).state, "reserved");
  refused(f.next(1));
  good(f.next(2, "agent-b"));
});

test("check and release need the same agent, PR, head and lease generation", () => {
  const f = fixture();
  good(f.enqueue(1));
  const first = good(f.next(1));
  good(f.run(f.identity(first)));
  refused(f.run(f.identity(first), "agent-b"));
  refused(f.run({ ...f.identity(first), head: OTHER_HEAD }));
  refused(f.run({ ...f.identity(first), pr: 2 }));
  refused(f.run({ ...f.identity(first), lease_id: "x".repeat(16) }));
  refused(f.run({ ...f.identity(first, "release"), lease_id: "x".repeat(16) }));
  assert.equal(f.entries().find((entry) => entry.pr === 1).state, "active");
  good(f.run(f.identity(first, "release")));
  good(f.enqueue(1));
  const second = good(f.next(1));
  assert.notEqual(second.lease_id, first.lease_id);
  refused(f.run(f.identity(first)));
});

test("release of one PR leaves a different PR lease active", () => {
  const f = fixture();
  good(f.run({ op: "rules", kind: "review", host_limit: 2 }, "admin", "admin"));
  good(f.enqueue(1));
  const first = good(f.next(1));
  good(f.enqueue(2));
  const second = good(f.next(2));
  good(f.run(f.identity(first, "release")));
  good(f.run(f.identity(second)));
  assert.equal(f.entries().filter((entry) => entry.state === "active").length, 1);
});

test("an expired review cannot pass the final ownership check", () => {
  const f = fixture();
  good(f.enqueue(1));
  const lease = good(f.next(1));
  assert.equal(lease.taken_at, T0);
  assert.equal(lease.hard_limit, T0 + 90 * MIN);
  assert.equal(lease.expires_at, T0 + 15 * MIN);
  f.at(T0 + 15 * MIN);
  refused(f.run(f.identity(lease)));
});

test("a changed head, closed PR or change request makes the queue entry void", () => {
  for (const change of [{ head: OTHER_HEAD }, { open: false }, { changes: true }]) {
    const f = fixture();
    good(f.enqueue(1, "agent-a", "merge"));
    f.pull(1, change);
    refused(f.next(1, "agent-a", "merge"));
    assert.ok(!f.entries().some((entry) => entry.pr === 1 && entry.state === "active"));
  }
});

test("only one agent can hold the merge lease of one base", () => {
  const f = fixture();
  good(f.enqueue(1, "agent-a", "merge"));
  good(f.enqueue(2, "agent-b", "merge"));
  const first = good(f.next(1, "agent-a", "merge"));
  assert.equal(first.expires_at, T0 + 10 * MIN);
  assert.equal(first.hard_limit, T0 + 10 * MIN);
  refused(f.next(2, "agent-b", "merge"));
  good(f.run(f.identity(first, "release")));
  const second = good(f.next(2, "agent-b", "merge"));
  assert.equal(second.pr, 2);
  assert.notEqual(second.lease_id, first.lease_id);
});

test("a merge holder gets only the first entry in queue order", () => {
  const f = fixture();
  good(f.enqueue(1, "agent-a", "merge"));
  good(f.enqueue(2, "agent-b", "merge"));
  const next = good(f.run({ op: "next", kind: "merge", base: "main" }, "agent-c"));
  assert.equal(next.pr, 1);
  good(f.run(f.identity(next), "agent-c"));
  refused(f.run(f.identity(next), "agent-a"));
});

test("during an automatic hold only a PR that fixes every hold issue can merge", () => {
  const f = fixture();
  f.facts.holds = [40, 41];
  f.pull(1);
  f.pull(2, { fixes: [40] });
  f.pull(3, { fixes: [40, 41] });
  good(f.enqueue(1, "agent-a", "merge"));
  good(f.enqueue(2, "agent-b", "merge"));
  refused(f.run({ op: "next", kind: "merge", base: "main" }));
  good(f.enqueue(3, "agent-c", "merge"));
  const chosen = good(f.run({ op: "next", kind: "merge", base: "main" }, "agent-d"));
  assert.equal(chosen.pr, 3);
});

test("a verified fix-hold PR goes before a normal review in the wait queue", () => {
  const f = fixture();
  f.facts.holds = [40];
  good(f.run({ op: "rules", kind: "review", review_limit: 1 }, "admin", "admin"));
  good(f.enqueue(1));
  const active = good(f.next(1));
  good(f.enqueue(2, "agent-b"));
  f.pull(3, { fixes: [40] });
  good(f.enqueue(3, "agent-c"));
  good(f.run(f.identity(active, "release")));
  assert.equal(f.entries().find((entry) => entry.pr === 3).state, "reserved");
  refused(f.next(2, "agent-b"));
});

test("workers cannot set limits, holds or priority, and overrides need a reason", () => {
  const f = fixture();
  good(f.enqueue(1, "agent-a", "merge"));
  for (const command of [
    { op: "rules", kind: "review", review_limit: 20 },
    { op: "hold", kind: "merge", hold: true, reason: "release freeze" },
    { op: "priority", kind: "merge", pr: 1, head: HEAD, base: "main", priority: "fix-hold", reason: "urgent" },
  ])
    refused(f.run(command));
  assert.equal(
    parseWorkflow(
      JSON.stringify({ op: "priority", kind: "merge", pr: 1, head: HEAD, base: "main", priority: "fix-hold" }),
    ).ok,
    false,
  );
  assert.equal(parseWorkflow(JSON.stringify({ op: "hold", kind: "merge", hold: true })).ok, false);
  good(f.run({ op: "hold", kind: "merge", hold: true, reason: "release freeze" }, "coordinator", "coordinator"));
  refused(f.run({ op: "next", kind: "merge", base: "main" }));
  const override = f.run(
    { op: "priority", kind: "merge", pr: 1, head: HEAD, base: "main", priority: "fix-hold", reason: "repair release" },
    "admin",
    "admin",
  );
  good(override);
  assert.ok(override.messages.length > 0, "the admin override has an audit event");
  good(f.run({ op: "next", kind: "merge", base: "main" }));
});

test("a manual clear restores current and future automatic holds", () => {
  const f = fixture();
  good(f.enqueue(1, "agent-a", "merge"));
  const hold = (value) =>
    f.run({ op: "hold", kind: "merge", hold: value, reason: "post-merge checks" }, "coordinator", "coordinator");
  good(hold(true));
  refused(f.run({ op: "next", kind: "merge", base: "main" }));
  good(hold(false));
  assert.equal(f.desk.snapshot().manual, null);
  f.facts.holds = [40];
  assert.equal(f.run({ op: "next", kind: "merge", base: "main" }).body.error.code, "merge_hold");
  good(hold(true));
  good(hold(false));
  assert.equal(f.run({ op: "next", kind: "merge", base: "main" }).body.error.code, "merge_hold");
  const listed = good(f.run({ op: "list", kind: "merge" }));
  assert.deepEqual(listed.hold, { hold: true, issues: [40] });
  f.facts.holds = [];
  assert.equal(good(f.run({ op: "next", kind: "merge", base: "main" })).pr, 1);
});

test("an older stored manual clear cannot disable automatic holds", () => {
  const f = fixture();
  good(f.enqueue(1, "agent-a", "merge"));
  const state = f.desk.snapshot();
  state.manual = { hold: false, reason: "old clear" };
  f.store.sql.exec("UPDATE workflow_state SET body = ? WHERE id = 1", JSON.stringify(state));
  f.facts.holds = [40];
  assert.equal(f.run({ op: "next", kind: "merge", base: "main" }).body.error.code, "merge_hold");
  assert.equal(f.desk.snapshot().manual, null);
});

test("a failed event write rolls back the reservation and queue entry", () => {
  const f = fixture();
  f.pull(1);
  f.store.failOn = "INSERT INTO messages";
  assert.throws(() => f.enqueue(1));
  assert.equal(f.log.lastSeq(), 0);
  assert.deepEqual(f.entries(), []);
  good(f.enqueue(1));
  assert.equal(f.entries().length, 1);
});

test("queue entries survive recreation of the service", () => {
  const f = fixture();
  good(f.enqueue(1));
  const before = f.entries();
  const restarted = new WorkflowDesk(f.store, new MessageLog(f.store));
  const after = restarted.run(CHANNEL, { op: "list", kind: "review" }, caller("agent-a"), T0, f.facts);
  assert.equal(after.status, 200);
  assert.deepEqual(after.body.entries, before);
});

test("heartbeats keep a review alive but cannot pass its hard limit", () => {
  const f = fixture();
  good(f.enqueue(1));
  const lease = good(f.next(1));
  for (let minute = 5; minute < 90; minute += 5) {
    f.desk.heartbeat("agent-a", T0 + minute * MIN);
  }
  f.at(T0 + 90 * MIN - 1);
  good(f.run(f.identity(lease)));
  f.at(T0 + 90 * MIN);
  refused(f.run(f.identity(lease)));
  f.desk.heartbeat("agent-a", T0 + 91 * MIN);
  refused(f.run(f.identity(lease)));
});

test("a missed heartbeat cannot revive an expired lease", () => {
  const f = fixture();
  good(f.enqueue(1));
  const lease = good(f.next(1));
  f.desk.heartbeat("agent-a", T0 + 15 * MIN);
  f.at(T0 + 15 * MIN);
  refused(f.run(f.identity(lease)));
});

test("the edge refuses client priority assertions and malformed queue fields", () => {
  const base = { op: "enqueue", kind: "review", pr: 1, head: HEAD, base: "main", host: "host-a" };
  assert.equal(parseWorkflow(JSON.stringify(base)).ok, true);
  for (const change of [
    { priority: "fix-hold" },
    { agent: "agent-b" },
    { pr: 0 },
    { pr: 1.5 },
    { pr: Number.MAX_SAFE_INTEGER },
    { head: "not-a-head" },
    { head: HEAD + "a" },
    { base: "../main" },
    { host: "host\nother" },
    { host: "x".repeat(65) },
  ])
    assert.equal(parseWorkflow(JSON.stringify({ ...base, ...change })).ok, false);
  for (const input of ["null", "[]", "true", "{", "0", '"enqueue"']) {
    assert.equal(parseWorkflow(input).ok, false);
  }
  for (const limit of [0, -1, 1.5, 33, "2", null]) {
    assert.equal(
      parseWorkflow(JSON.stringify({ op: "rules", kind: "review", review_limit: limit, reason: "capacity" })).ok,
      false,
    );
  }
});

test("fuzz queue admission never gives two live leases for one PR or base", () => {
  const f = fixture();
  let seed = 82;
  const random = (n) => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return seed % n;
  };
  for (let step = 0; step < 500; step++) {
    const pr = random(10) + 1;
    const agent = `agent-${random(4)}`;
    const kind = random(2) ? "review" : "merge";
    f.at(T0 + step * 10_000);
    if (random(3) === 0) f.enqueue(pr, agent, kind);
    else if (random(2) === 0) f.next(pr, agent, kind);
    else {
      const mine = f
        .entries()
        .find((entry) => entry.agent === agent && entry.kind === kind && entry.state === "active");
      if (mine) f.run(f.identity(mine, "release"), agent);
    }
    const entries = f.entries().filter((entry) => entry.state === "active");
    const reviews = entries.filter((entry) => entry.kind === "review");
    const merges = entries.filter((entry) => entry.kind === "merge");
    assert.ok(reviews.length <= 2);
    assert.equal(new Set(reviews.map((entry) => entry.pr)).size, reviews.length);
    assert.equal(new Set(reviews.map((entry) => entry.host)).size, reviews.length);
    assert.equal(new Set(merges.map((entry) => entry.base)).size, merges.length);
  }
});
