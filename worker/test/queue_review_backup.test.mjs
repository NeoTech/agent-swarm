// A format 2 snapshot keeps the review results and the rule `require_clean_review` of NeoTech/agent-swarm#185, and restore validates them strictly; local SQLite, no Cloudflare account.

import assert from "node:assert/strict";
import { test } from "node:test";
import { ChannelBackup } from "../dist/backup.js";
import { LeaseDesk } from "../dist/lease_desk.js";
import { MessageLog } from "../dist/log.js";
import { WorkflowDesk } from "../dist/workflow_desk.js";
import { MAX_REVIEWS } from "../dist/review_record.js";
import { storage } from "./support/sqlite.mjs";

const CHANNEL = "example/test";
const T0 = Date.parse("2026-12-02T00:00:00.000Z");
const HEAD = "a".repeat(40);
const caller = (agent, role = "worker") => ({ agent, role, actor: agent, limits: null });

function setup() {
  const db = storage();
  const log = new MessageLog(db);
  new LeaseDesk(db, log, { ttlMs: 900_000, reviewLimitMs: 5_400_000 });
  return { db, log, workflow: new WorkflowDesk(db, log), backup: new ChannelBackup(db, log) };
}
function queue(f, input, agent = "agent-a", role = "worker", now = T0) {
  const answer = f.workflow.run(CHANNEL, input, caller(agent, role), now);
  assert.ok(answer.status < 300, JSON.stringify(answer.body));
  return answer.body;
}
/** A channel with a clean review of PR 7, a changes review of PR 8, the rule on and a merge entry of PR 7. */
function source() {
  const f = setup();
  for (const [pr, verdict] of [
    [7, "clean"],
    [8, "changes"],
  ]) {
    const id = { kind: "review", pr, head: HEAD, base: "main" };
    queue(f, { op: "enqueue", ...id, host: "h" }, "reviewer");
    const lease = queue(f, { op: "next", ...id }, "reviewer");
    queue(f, { op: "release", ...id, lease_id: lease.lease_id, verdict }, "reviewer");
  }
  queue(f, { op: "rules", kind: "merge", require_clean_review: true, reason: "gate" }, "admin-a", "admin");
  queue(f, { op: "enqueue", kind: "merge", pr: 7, head: HEAD, base: "main" });
  return f;
}

test("a snapshot keeps the review results and the rule, and the restored queue still refuses an unreviewed merge", () => {
  const snapshot = source().backup.export(CHANNEL, T0 + 10);
  assert.deepEqual(
    snapshot.workflow.reviews.map((r) => [r.pr, r.verdict, r.agent]),
    [
      [7, "clean", "reviewer"],
      [8, "changes", "reviewer"],
    ],
  );
  assert.equal(snapshot.workflow.rules.require_clean_review, true);
  const target = setup();
  target.backup.restore(snapshot, CHANNEL, T0 + 20);
  const list = queue(target, { op: "list", kind: "merge" }, "agent-a", "worker", T0 + 20);
  assert.equal(list.entries[0].review.verdict, "clean");
  const refused = target.workflow.run(
    CHANNEL,
    { op: "enqueue", kind: "merge", pr: 8, head: HEAD, base: "main" },
    caller("agent-b"),
    T0 + 21,
  );
  assert.equal(refused.body.error.code, "review_required");
});

test("a snapshot of a channel without review results has the old workflow fields only", () => {
  const f = setup();
  queue(f, { op: "enqueue", kind: "merge", pr: 7, head: HEAD, base: "main" });
  const snapshot = f.backup.export(CHANNEL, T0 + 10);
  assert.deepEqual(Object.keys(snapshot.workflow).sort(), ["entries", "manual", "rules", "serial"]);
  assert.deepEqual(Object.keys(snapshot.workflow.rules).sort(), ["agent_limit", "host_limit", "review_limit"]);
  setup().backup.restore(snapshot, CHANNEL, T0 + 20);
});

test("restore refuses a bad review result or a bad rule and writes nothing", () => {
  const snapshot = source().backup.export(CHANNEL, T0 + 10);
  const changes = [
    (w) => (w.rules.require_clean_review = false),
    (w) => (w.rules.require_clean_review = "yes"),
    (w) => (w.reviews = []),
    (w) => (w.reviews = {}),
    (w) => (w.reviews[0].verdict = "approved"),
    (w) => (w.reviews[0].head = "not-a-sha"),
    (w) => (w.reviews[0].pr = 0),
    (w) => (w.reviews[0].base = "a..b"),
    (w) => (w.reviews[0].agent = "github:sam"),
    (w) => (w.reviews[0].at = T0 + 10 + 1),
    (w) => (w.reviews[0].secret = "x"),
    (w) => delete w.reviews[0].agent,
    (w) => (w.reviews[1] = { ...w.reviews[0] }),
    (w) => (w.reviews = Array.from({ length: MAX_REVIEWS + 1 }, (_, n) => ({ ...w.reviews[0], pr: n + 1 }))),
  ];
  for (const change of changes) {
    const copy = structuredClone(snapshot);
    change(copy.workflow);
    const target = setup();
    assert.throws(() => target.backup.restore(copy, CHANNEL, T0 + 20), /invalid channel backup/, String(change));
    assert.equal(target.log.lastSeq(), 0, String(change));
    assert.equal(target.db.sql.exec("SELECT COUNT(*) AS n FROM workflow_state").toArray()[0].n, 0);
  }
});
