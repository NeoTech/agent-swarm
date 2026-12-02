// The post-merge result of a base and the red-main merge hold (NeoTech/agent-swarm#190): the queue desk on local SQLite with a broker clock. No GitHub and no Cloudflare account.

import { test } from "node:test";
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { AuditLog } from "../dist/audit.js";
import { MessageLog } from "../dist/log.js";
import { WorkflowDesk } from "../dist/workflow_desk.js";
import { parseWorkflow } from "../dist/workflow_rules.js";
import { exportWorkflow, parseWorkflowState, workflowIsEmpty } from "../dist/backup_workflow.js";
import { MAX_MAIN_BASES } from "../dist/main_result.js";
import { storage } from "./support/sqlite.mjs";

const T0 = Date.UTC(2026, 11, 2, 9);
const CHANNEL = "example/repo";
const RED_HEAD = "c".repeat(40);
const FIX_HEAD = "d".repeat(40);
const PR_HEAD = "a".repeat(40);
const caller = (agent, role) => ({ agent, role, actor: `${agent} (${role})`, limits: null, token: null });

function fixture() {
  const store = storage();
  const log = new MessageLog(store);
  const audit = new AuditLog(store);
  const desk = new WorkflowDesk(store, log, audit);
  let now = T0;
  const run = (input, agent = "agent-a", role = "worker") => desk.run(CHANNEL, input, caller(agent, role), now);
  const report = (result, run_number, head = RED_HEAD, base = "main", role = "ci-reporter") =>
    run({ op: "main_result", kind: "merge", base, head, run: run_number, result }, "ci-main", role);
  const enqueue = (pr, agent = "agent-a", base = "main") =>
    run({ op: "enqueue", kind: "merge", pr, head: PR_HEAD, base }, agent);
  const next = (agent = "agent-a", base = "main") => run({ op: "next", kind: "merge", base }, agent);
  const events = (name) =>
    log
      .replay(0, 1000, now)
      .messages.filter((m) => m.event === name)
      .map((m) => JSON.parse(m.body));
  const auditLines = () => audit.entries({ op: "merge_hold" }, now);
  return { store, log, desk, run, report, enqueue, next, events, auditLines, at: (t) => (now = t) };
}

test("a red post-merge result holds the merges of its base; a later green result clears the hold", () => {
  const f = fixture();
  assert.equal(f.enqueue(10).status, 201);
  const red = f.report("red", 41);
  assert.equal(red.status, 200, JSON.stringify(red.body));
  assert.deepEqual(red.body, {
    base: "main",
    result: "red",
    head: RED_HEAD,
    run: 41,
    hold: true,
    at: T0,
    by: "ci-main (ci-reporter)",
  });
  const held = f.next();
  assert.deepEqual([held.status, held.body.error.code], [409, "merge_hold"]);
  assert.match(held.body.error.message, /main is red: post-merge run 41/);
  assert.equal(f.report("green", 42, FIX_HEAD).status, 200);
  assert.equal(f.next().status, 201, "the green result lifts the hold");
  assert.deepEqual(
    f.events("main_result").map((e) => [e.base, e.result, e.run, e.hold]),
    [
      ["main", "red", 41, true],
      ["main", "green", 42, false],
    ],
  );
  const lines = f.auditLines();
  assert.equal(lines.length, 2, "each change of the hold has an audit line");
  assert.match(lines[1].target, /main hold on for main: post-merge run 41 red/);
  assert.match(lines[0].target, /main hold off for main: post-merge run 42 green/);
});

test("the red hold stops check and an active take of the base, and holds only its own base", () => {
  const f = fixture();
  f.enqueue(10);
  f.enqueue(11, "agent-b", "release/v1");
  const taken = f.next().body;
  f.report("red", 7);
  const identity = { kind: "merge", pr: 10, head: PR_HEAD, base: "main", lease_id: taken.lease_id };
  assert.equal(f.run({ op: "check", ...identity }).body.error.code, "merge_hold");
  assert.equal(f.next().body.error.code, "merge_hold", "a repeated take of the active entry is refused");
  assert.equal(f.next("agent-b", "release/v1").status, 201, "a red main does not hold release/v1");
  assert.equal(f.run({ op: "release", ...identity }).status, 200, "a release is never refused");
});

test("an admin fix-hold override merges the fix through a red main", () => {
  const f = fixture();
  f.enqueue(10);
  f.enqueue(11, "agent-b");
  f.report("red", 7);
  const priority = { op: "priority", kind: "merge", pr: 11, head: PR_HEAD, base: "main", reason: "fix red main" };
  assert.equal(f.run({ ...priority, priority: "fix-hold" }, "boss", "admin").status, 200);
  const fix = f.next("agent-b");
  assert.equal(fix.status, 201, JSON.stringify(fix.body));
  assert.equal(fix.body.pr, 11);
});

test("an older run cannot change the result: a late green does not clear a newer red", () => {
  const f = fixture();
  f.enqueue(10);
  f.report("red", 50);
  for (const [result, run, head] of [
    ["green", 49, FIX_HEAD],
    ["green", 50, FIX_HEAD],
  ]) {
    const stale = f.report(result, run, head);
    assert.deepEqual([stale.status, stale.body.error.code], [409, "stale_result"], `${result} ${run}`);
  }
  assert.equal(f.next().body.error.code, "merge_hold", "the hold stays");
  // A re-run of the same run and head can turn green.
  assert.equal(f.report("green", 50).status, 200);
  assert.equal(f.next().status, 201);
});

test("a repeated report changes nothing and writes no second event; a retry after an admin clear does not hold again", () => {
  const f = fixture();
  f.enqueue(10);
  f.report("red", 5);
  const seq = f.log.lastSeq();
  assert.equal(f.report("red", 5).status, 200);
  assert.equal(f.log.lastSeq(), seq, "a retry writes no event");
  const clear = f.run({ op: "main_clear", kind: "merge", base: "main", reason: "flaky runner" }, "boss", "admin");
  assert.equal(clear.status, 200, JSON.stringify(clear.body));
  assert.equal(clear.body.hold, false);
  assert.equal(f.report("red", 5).status, 200);
  assert.equal(f.next().status, 201, "the retry of the cleared run does not hold again");
  assert.equal(f.events("main_clear").length, 1);
  assert.equal(f.events("main_clear")[0].reason, "flaky runner");
  assert.ok(f.auditLines().some((line) => line.why === "flaky runner" && /main hold off for main/.test(line.target)));
  // A newer red holds again.
  f.report("red", 6);
  assert.equal(f.desk.gauges(T0).hold.source, "main_red");
});

test("a false or restarted run number cannot lock a base: an admin reset forgets the stored result", () => {
  const f = fixture();
  f.enqueue(10);
  // A leaked token, or a workflow that starts its run numbers again, stores a run far ahead of the real runs.
  assert.equal(f.report("green", Number.MAX_SAFE_INTEGER, FIX_HEAD).status, 200);
  assert.equal(f.report("red", 7).body.error.code, "stale_result", "the real red run is refused");
  const clear = { op: "main_clear", kind: "merge", base: "main", reason: "run numbers restarted" };
  assert.deepEqual(f.run(clear, "boss", "admin").body, { base: "main", hold: false }, "a plain clear changes nothing");
  assert.equal(f.run({ ...clear, reset: true }, "ci-main", "ci-reporter").status, 403, "only an admin resets");
  const reset = f.run({ ...clear, reset: true }, "boss", "admin");
  assert.deepEqual([reset.status, reset.body], [200, { base: "main", hold: false, reset: true }]);
  assert.deepEqual(f.run({ op: "list", kind: "merge" }, "r", "reader").body.main, [], "the record is gone");
  assert.equal(f.events("main_clear").at(-1).reset, true);
  assert.ok(f.auditLines().some((line) => /main result reset for main/.test(line.target)));
  assert.equal(f.report("red", 7).status, 200, "the next real run is taken");
  assert.equal(f.next().body.error.code, "merge_hold");
});

test("an admin reset frees a slot of the base limit", () => {
  const f = fixture();
  for (let n = 0; n < MAX_MAIN_BASES; n++) f.report("green", 1, RED_HEAD, `b${n}`);
  assert.equal(f.report("red", 1, RED_HEAD, "main").status, 413);
  f.run({ op: "main_clear", kind: "merge", base: "b0", reason: "old branch", reset: true }, "boss", "admin");
  assert.equal(f.report("red", 1, RED_HEAD, "main").status, 200);
  // A reset of a held base lifts the hold and forgets the run.
  f.enqueue(10);
  const reset = { op: "main_clear", kind: "merge", base: "main", reason: "new workflow", reset: true };
  assert.equal(f.run(reset, "boss", "admin").body.reset, true);
  assert.equal(f.next().status, 201, "the reset lifted the red hold");
  assert.equal(f.desk.gauges(T0).hold.hold, false);
  assert.equal(f.report("red", 1, RED_HEAD, "main").status, 200, "the same run counts again");
});

test("only an admin clears the red hold; a coordinator or the holder of a manual hold cannot", () => {
  const f = fixture();
  f.report("red", 5);
  const clear = { op: "main_clear", kind: "merge", base: "main", reason: "looks fine" };
  for (const role of ["worker", "coordinator", "channel-admin", "ci-reporter"]) {
    const answer = f.run(clear, "someone", role);
    assert.deepEqual([answer.status, answer.body.error.code], [403, "forbidden"], role);
  }
  const off = { op: "hold", kind: "merge", hold: false, reason: "lift" };
  assert.equal(f.run(off, "boss", "admin").status, 200);
  f.enqueue(10);
  assert.equal(f.next().body.error.code, "merge_hold", "the manual clear does not lift a red main");
  const none = f.run({ ...clear, base: "release/v9" }, "boss", "admin");
  assert.deepEqual([none.status, none.body], [200, { base: "release/v9", hold: false }], "a clear is idempotent");
});

test("only a ci-reporter or an admin reports a result", () => {
  const f = fixture();
  for (const role of ["reader", "sender", "worker", "coordinator", "channel-admin", "bridge", "console"]) {
    const answer = f.report("red", 1, RED_HEAD, "main", role);
    assert.deepEqual([answer.status, answer.body.error.code], [403, "forbidden"], role);
  }
  assert.equal(f.report("red", 1, RED_HEAD, "main", "admin").status, 200);
});

test("the list answer keeps the manual hold in hold and adds the result of each base in main", () => {
  const f = fixture();
  f.report("red", 3);
  const list = f.run({ op: "list", kind: "merge" }, "reader-1", "reader").body;
  assert.deepEqual(list.hold, { hold: false }, "an old client reads the manual hold as before");
  assert.deepEqual(
    list.main.map((r) => [r.base, r.result, r.run, r.hold]),
    [["main", "red", 3, true]],
  );
  assert.deepEqual(f.desk.gauges(T0).hold, {
    hold: true,
    reason: `main is red: post-merge run 3 failed at ${RED_HEAD.slice(0, 12)}`,
    source: "main_red",
  });
  f.run({ op: "hold", kind: "merge", hold: true, reason: "cut v1" }, "boss", "admin");
  assert.equal(f.desk.gauges(T0).hold.source, "manual", "the manual hold comes first");
});

test("the broker keeps the result of at most MAX_MAIN_BASES bases", () => {
  const f = fixture();
  for (let n = 0; n < MAX_MAIN_BASES; n++) assert.equal(f.report("green", 1, RED_HEAD, `b${n}`).status, 200);
  const full = f.report("red", 1, RED_HEAD, "one-more");
  assert.deepEqual([full.status, full.body.error.code], [413, "queue_full"]);
  assert.equal(f.report("red", 2, RED_HEAD, "b0").status, 200, "a known base still takes a new result");
});

test("the parser takes only a well-formed result report and admin clear", () => {
  const good = { op: "main_result", kind: "merge", base: "main", head: RED_HEAD, run: 1, result: "red" };
  assert.ok(parseWorkflow(JSON.stringify(good)).ok);
  for (const bad of [
    { ...good, kind: "review" },
    { ...good, result: "yellow" },
    { ...good, run: 0 },
    { ...good, run: 1.5 },
    { ...good, run: "1" },
    { ...good, head: "abc" },
    { ...good, base: "a..b" },
    { ...good, pr: 1 },
    { ...good, reason: "x" },
    { op: "main_result", kind: "merge", base: "main", head: RED_HEAD, result: "red" },
    { op: "main_result", kind: "merge", head: RED_HEAD, run: 1, result: "red" },
    { op: "main_clear", kind: "merge", base: "main" },
    { op: "main_clear", kind: "merge", reason: "ok" },
    { op: "main_clear", kind: "merge", base: "main", reason: "ok", hold: false },
    { op: "main_clear", kind: "merge", base: "main", reason: "ok", reset: "yes" },
    { ...good, reset: true },
  ])
    assert.ok(!parseWorkflow(JSON.stringify(bad)).ok, JSON.stringify(bad));
  assert.ok(parseWorkflow(JSON.stringify({ op: "main_clear", kind: "merge", base: "main", reason: "ok" })).ok);
  assert.ok(
    parseWorkflow(JSON.stringify({ op: "main_clear", kind: "merge", base: "main", reason: "ok", reset: true })).ok,
  );
});

test("a backup keeps the red hold; an old backup without it still restores; a red hold makes a target not empty", () => {
  const f = fixture();
  assert.equal("main" in exportWorkflow(f.store), false, "no result: the old export form");
  f.report("red", 9);
  const exported = exportWorkflow(f.store);
  assert.deepEqual(
    exported.main.map((r) => [r.base, r.hold]),
    [["main", true]],
  );
  assert.deepEqual(parseWorkflowState(structuredClone(exported), T0), exported);
  assert.equal(workflowIsEmpty(f.store), false);
  const old = { entries: [], serial: 0, rules: { review_limit: 2, host_limit: 1, agent_limit: 32 }, manual: null };
  assert.deepEqual(parseWorkflowState(structuredClone(old), T0), old);
  for (const broken of [
    { ...exported, main: [{ ...exported.main[0], result: "blue" }] },
    { ...exported, main: [{ ...exported.main[0], hold: true, result: "green" }] },
    { ...exported, main: [{ ...exported.main[0], at: T0 + 60 * 60 * 1000 }] },
    { ...exported, main: [exported.main[0], exported.main[0]] },
    { ...exported, main: [{ ...exported.main[0], extra: 1 }] },
  ])
    assert.throws(() => parseWorkflowState(structuredClone(broken), T0), /invalid channel backup/);
});

test("a backup with a token form or a bad actor text in a post-merge result does not restore", () => {
  const f = fixture();
  f.report("red", 9);
  const exported = exportWorkflow(f.store);
  const record = exported.main[0];
  // Each of these is a valid branch name, so only the token guard of each text field stops it (review of PR #240).
  const tokenBases = [
    `issue/coor1.${randomBytes(8).toString("hex")}.${"A".repeat(43)}`,
    `ghp_${"a".repeat(36)}`,
    `fix/github_pat_${"B1".repeat(20)}`,
  ];
  const badActors = [
    "",
    "   ",
    "ci\u007f",
    "ci\u0085",
    "ci\u009b[2J",
    "ci\nnext",
    "x".repeat(201),
    `ghp_${"a".repeat(36)}`,
  ];
  for (const broken of [
    ...tokenBases.map((base) => ({ ...record, base })),
    ...badActors.map((by) => ({ ...record, by })),
  ])
    assert.throws(
      () => parseWorkflowState({ ...structuredClone(exported), main: [broken] }, T0),
      /invalid channel backup/,
      JSON.stringify(broken),
    );
  assert.deepEqual(
    parseWorkflowState({ ...structuredClone(exported), main: [{ ...record, by: "admin secret" }] }, T0).main[0].by,
    "admin secret",
  );
});

test("a green result keeps an active manual hold and the red hold of another base", () => {
  const f = fixture();
  f.enqueue(10);
  f.enqueue(11, "agent-b", "release/v1");
  f.report("red", 4, RED_HEAD, "main");
  f.report("red", 8, RED_HEAD, "release/v1");
  f.run({ op: "hold", kind: "merge", hold: true, reason: "cut v1" }, "boss", "admin");
  assert.equal(f.report("green", 5, FIX_HEAD, "main").status, 200);
  const manual = f.next();
  assert.deepEqual([manual.status, manual.body.error.code], [409, "merge_hold"], "the manual hold stays on");
  assert.equal(f.desk.gauges(T0).hold.source, "manual");
  f.run({ op: "hold", kind: "merge", hold: false, reason: "cut done" }, "boss", "admin");
  assert.equal(f.next().status, 201, "main is green and the manual hold is off");
  const other = f.next("agent-b", "release/v1");
  assert.deepEqual(
    [other.status, other.body.error.code],
    [409, "merge_hold"],
    "the green of main keeps release/v1 red",
  );
  assert.match(other.body.error.message, /release\/v1 is red: post-merge run 8/);
  assert.deepEqual(
    f.run({ op: "list", kind: "merge" }, "r", "reader").body.main.map((r) => [r.base, r.result, r.hold]),
    [
      ["main", "green", false],
      ["release/v1", "red", true],
    ],
  );
});
