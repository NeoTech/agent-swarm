// Queue gauges from docs/protocol.md; local SQLite and an explicit broker clock test expiry without Cloudflare.
import { test } from "node:test";
import assert from "node:assert/strict";
import { WorkflowDesk } from "../dist/workflow_desk.js";
import { MessageLog } from "../dist/log.js";
import { storage } from "./support/sqlite.mjs";

const T0 = Date.UTC(2026, 10, 30, 12);
function fixture() {
  const store = storage();
  const log = new MessageLog(store);
  const desk = new WorkflowDesk(store, log);
  const run = (input, now = T0, agent = "agent-a") => {
    const answer = desk.run("example/repo", input, { agent, role: "admin", actor: agent, limits: null }, now);
    assert.ok(answer.status < 300);
    return answer.body;
  };
  const enqueue = (kind, pr, now = T0) =>
    run({ op: "enqueue", kind, pr, head: "a".repeat(40), base: "main", host: `host-${pr}` }, now, `agent-${pr}`);
  return { store, log, desk, run, enqueue };
}

test("queue gauges read configured limits, waiting age, occupied slots and manual holds", () => {
  const f = fixture();
  f.run({ op: "rules", kind: "review", review_limit: 3, reason: "capacity" });
  for (let pr = 1; pr <= 4; pr++) f.enqueue("review", pr);
  f.run({ op: "next", kind: "review", pr: 1 }, T0, "agent-1");
  f.enqueue("merge", 5, T0 + 100);
  f.run({ op: "hold", kind: "merge", hold: true, reason: "main is red" }, T0 + 100);
  const before = f.desk.snapshot();
  const seq = f.log.lastSeq();
  assert.deepEqual(f.desk.gauges(T0 + 1000), {
    review_slots: { used: 3, limit: 3 },
    queues: { review: { depth: 3, oldest_age_ms: 1000 }, merge: { depth: 1, oldest_age_ms: 900 } },
    hold: { hold: true, reason: "main is red", source: "manual" },
  });
  assert.deepEqual(f.desk.snapshot(), before);
  assert.equal(f.log.lastSeq(), seq);
  assert.deepEqual(new WorkflowDesk(f.store, f.log).gauges(T0 + 1000), f.desk.gauges(T0 + 1000));
  f.run({ op: "hold", kind: "merge", hold: false, reason: "checks pass" }, T0 + 1000);
  assert.deepEqual(f.desk.gauges(T0 + 1000).hold, { hold: false, reason: null, source: null });
});

test("gauges exclude expired leases and return missed reservations to queue depth without writes", () => {
  const f = fixture();
  f.enqueue("review", 1);
  f.enqueue("review", 2);
  f.run({ op: "next", kind: "review", pr: 1 }, T0, "agent-1");
  f.enqueue("merge", 3);
  f.run({ op: "next", kind: "merge", base: "main" }, T0, "agent-3");
  assert.deepEqual(f.desk.gauges(T0 + 60_000).review_slots, { used: 1, limit: 2 });
  const expired = f.desk.gauges(T0 + 900_000);
  assert.deepEqual(expired.review_slots, { used: 0, limit: 2 });
  assert.deepEqual(expired.queues, {
    review: { depth: 1, oldest_age_ms: 900_000 },
    merge: { depth: 0, oldest_age_ms: null },
  });
});

test("empty queues and old entries have no invented age, and clock rollback cannot give a negative age", () => {
  const f = fixture();
  assert.deepEqual(f.desk.gauges(T0).queues, {
    review: { depth: 0, oldest_age_ms: null },
    merge: { depth: 0, oldest_age_ms: null },
  });
  f.enqueue("merge", 1);
  assert.equal(f.desk.gauges(T0 - 100).queues.merge.oldest_age_ms, 0);
  const state = f.desk.snapshot();
  delete state.entries[0].enqueued_at;
  f.store.sql.exec("UPDATE workflow_state SET body = ? WHERE id = 1", JSON.stringify(state));
  f.enqueue("merge", 2, T0 + 10);
  assert.deepEqual(f.desk.gauges(T0 + 100).queues.merge, { depth: 2, oldest_age_ms: null });
});
