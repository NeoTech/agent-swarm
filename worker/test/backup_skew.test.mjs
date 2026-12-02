// Restore of a snapshot from a source broker whose clock is ahead of the target clock (NeoTech/agent-swarm#224) on local SQLite; Cloudflare Durable Objects transaction API.

import assert from "node:assert/strict";
import { test } from "node:test";
import { ChannelBackup } from "../dist/backup.js";
import { LeaseDesk } from "../dist/lease_desk.js";
import { MessageLog } from "../dist/log.js";
import { WorkflowDesk } from "../dist/workflow_desk.js";
import { storage } from "./support/sqlite.mjs";

const CHANNEL = "example/test";
/** The source broker clock. The target clock is SKEW behind it. */
const SRC = Date.parse("2026-11-01T00:00:00.000Z");
const SKEW = 180_000;
const EXPORTED = SRC + 10;
const NOW = EXPORTED - SKEW;
const TIMES = { ttlMs: 900_000, reviewLimitMs: 5_400_000 };
const HEAD = "a".repeat(40);
const caller = (agent, role = "worker") => ({ agent, role, actor: agent, limits: null });

function setup() {
  const db = storage();
  const log = new MessageLog(db);
  return {
    db,
    log,
    desk: new LeaseDesk(db, log, TIMES),
    workflow: new WorkflowDesk(db, log),
    backup: new ChannelBackup(db, log),
  };
}
function good(answer) {
  assert.ok(answer.status >= 200 && answer.status < 300, JSON.stringify(answer.body));
  return answer.body;
}
const queue = (f, input, agent, at = SRC) => good(f.workflow.run(CHANNEL, input, caller(agent), at));
const count = (db, table) => db.sql.exec(`SELECT COUNT(*) AS n FROM ${table}`).toArray()[0].n;
function changed(snapshot, change) {
  const copy = structuredClone(snapshot);
  change(copy);
  return copy;
}
function refused(snapshot, why, now = NOW) {
  const target = setup();
  assert.throws(() => target.backup.restore(snapshot, CHANNEL, now), /invalid channel backup/, why);
  assert.equal(target.log.lastSeq(), 0, why);
  assert.equal(count(target.db, "leases"), 0, why);
}

/** Lease and queue activity in the last second before the export, by the source clock. */
function source() {
  const f = setup();
  good(f.desk.take(CHANNEL, "agent-w", { key: "issue:3", kind: "work", modules: ["cli"], pr: null }, SRC));
  queue(f, { op: "enqueue", kind: "merge", pr: 1, head: HEAD, base: "main" }, "agent-m");
  queue(f, { op: "next", kind: "merge", base: "main" }, "agent-m");
  queue(f, { op: "enqueue", kind: "review", pr: 5, head: HEAD, base: "main", host: "h1" }, "agent-r");
  queue(f, { op: "enqueue", kind: "review", pr: 6, head: HEAD, base: "main", host: "h2" }, "agent-a");
  queue(f, { op: "next", kind: "review", pr: 6 }, "agent-a");
  queue(f, { op: "enqueue", kind: "merge", pr: 2, head: HEAD, base: "main" }, "agent-b");
  const snapshot = f.backup.export(CHANNEL, EXPORTED);
  assert.deepEqual(
    snapshot.workflow.entries.map((e) => [e.kind, e.pr, e.state]),
    [
      ["merge", 1, "active"],
      ["review", 5, "reserved"],
      ["review", 6, "active"],
      ["merge", 2, "waiting"],
    ],
  );
  return snapshot;
}

test("an immediate restore from a source broker with a clock ahead keeps its leases and queue", () => {
  const snapshot = source();
  const target = setup();
  target.backup.restore(snapshot, CHANNEL, NOW);
  // Restored times stay the source broker times: the export at the export time is the same snapshot.
  assert.deepEqual(target.backup.export(CHANNEL, EXPORTED), snapshot);
  // The work lease is live at the target and has one holder: a second take is refused.
  const again = target.desk.take(CHANNEL, "agent-x", { key: "issue:3", kind: "work", modules: [], pr: null }, NOW);
  assert.ok(again.status >= 400, JSON.stringify(again.body));
});

test("the upper time bounds of a clock-ahead snapshot hold at the export time", () => {
  const snapshot = source();
  const entry = (s, kind, pr) => s.workflow.entries.find((e) => e.kind === kind && e.pr === pr);
  const lease = (s) => s.leases.find((l) => l.key === "issue:3");
  const cases = {
    "lease taken after the export": (s) => (lease(s).taken_ms = EXPORTED + 1),
    "lease expiry past the export time + 4 h 15 min": (s) => (lease(s).expires_ms = EXPORTED + 15_300_001),
    "entry enqueued after the export": (s) => (entry(s, "merge", 2).enqueued_at = EXPORTED + 1),
    "reservation past the export time + 1 min": (s) => (entry(s, "review", 5).reserved_until = EXPORTED + 60_001),
    "active entry taken after the export": (s) =>
      Object.assign(entry(s, "merge", 1), { taken_at: EXPORTED + 1, expires_at: EXPORTED + 2 }),
    "active expiry past the export time + 15 min": (s) =>
      Object.assign(entry(s, "review", 6), { expires_at: EXPORTED + 900_001, hard_limit: EXPORTED + 900_001 }),
  };
  for (const [why, change] of Object.entries(cases)) refused(changed(snapshot, change), why);
  // The 5-minute limit of the export time stays.
  refused(snapshot, "export time more than 5 minutes after now", EXPORTED - 300_001);
  setup().backup.restore(snapshot, CHANNEL, EXPORTED - 300_000);
});
