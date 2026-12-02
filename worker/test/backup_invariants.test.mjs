// A restored snapshot keeps each invariant of the live lease table and queue (NeoTech/agent-swarm#214, review of PR 217) on local SQLite; Cloudflare Durable Objects transaction API.

import assert from "node:assert/strict";
import { test } from "node:test";
import { ChannelBackup } from "../dist/backup.js";
import { bridgeLease } from "../dist/bridge_desk.js";
import { LeaseDesk } from "../dist/lease_desk.js";
import { MessageLog } from "../dist/log.js";
import { WorkflowDesk } from "../dist/workflow_desk.js";
import { storage } from "./support/sqlite.mjs";

const CHANNEL = "example/test";
const T0 = Date.parse("2026-11-01T00:00:00.000Z");
const TIMES = { ttlMs: 900_000, reviewLimitMs: 5_400_000 };
const HEAD = "a".repeat(40);
const caller = (agent, role = "worker") => ({ agent, role, actor: agent, limits: null });

function setup() {
  const db = storage();
  const log = new MessageLog(db);
  const desk = new LeaseDesk(db, log, TIMES);
  const workflow = new WorkflowDesk(db, log);
  return { db, log, desk, workflow, backup: new ChannelBackup(db, log) };
}
function good(answer) {
  assert.ok(answer.status >= 200 && answer.status < 300, JSON.stringify(answer.body));
  return answer.body;
}
function queue(f, input, agent = "agent-a", role = "worker", now = T0) {
  return good(f.workflow.run(CHANNEL, input, caller(agent, role), now));
}
const review = (pr, host) => ({ op: "enqueue", kind: "review", pr, head: HEAD, base: "main", host });
const merge = (pr, extra = {}) => ({ op: "enqueue", kind: "merge", pr, head: HEAD, base: "main", ...extra });
const find = (snapshot, test) => snapshot.workflow.entries.find(test);
const count = (db, table) => db.sql.exec(`SELECT COUNT(*) AS n FROM ${table}`).toArray()[0].n;

/** The restore refuses the snapshot and writes nothing. */
function refused(snapshot, why) {
  const target = setup();
  assert.throws(() => target.backup.restore(snapshot, CHANNEL, T0 + 20), /invalid channel backup/, why);
  assert.equal(target.log.lastSeq(), 0, why);
  assert.equal(target.log.channelName(), null, why);
  assert.equal(count(target.db, "leases"), 0, why);
  assert.equal(count(target.db, "workflow_state"), 0, why);
}
/** A copy of the snapshot with one change. */
function changed(snapshot, change) {
  const copy = structuredClone(snapshot);
  change(copy);
  return copy;
}

/** Two review entries of PR 5: agent-a has the reservation, agent-b waits for it. */
function reviews() {
  const f = setup();
  queue(f, review(5, "h1"));
  queue(f, review(5, "h2"), "agent-b");
  const snapshot = f.backup.export(CHANNEL, T0 + 10);
  assert.deepEqual(
    snapshot.workflow.entries.map((e) => [e.agent, e.state]),
    [
      ["agent-a", "reserved"],
      ["agent-b", "waiting"],
    ],
  );
  setup().backup.restore(snapshot, CHANNEL, T0 + 20);
  return snapshot;
}

test("restore refuses two review leases of one PR, equal entries and a review beside a live legacy review lease", () => {
  const snapshot = reviews();
  const reserve = (s) => {
    const e = find(s, (e) => e.agent === "agent-b");
    Object.assign(e, { state: "reserved", lease_id: "b".repeat(16), reserved_until: T0 + 60_000 });
  };
  refused(changed(snapshot, reserve), "two reservations of one PR");
  const twin = (s) => {
    s.workflow.serial += 1;
    s.workflow.entries.push({ ...find(s, (e) => e.agent === "agent-b"), id: s.workflow.serial });
  };
  refused(changed(snapshot, twin), "two equal waiting entries");

  // A live legacy review lease: the live broker reserves no review while it is held.
  const legacy = setup();
  good(legacy.desk.take(CHANNEL, "agent-r", { key: "review", kind: "review", modules: [], pr: 9 }, T0));
  const withLease = legacy.backup.export(CHANNEL, T0 + 10);
  refused({ ...withLease, workflow: snapshot.workflow }, "a reservation beside a live legacy review lease");
  // Waiting entries beside the legacy lease are a live state: the restore takes them.
  const waiting = changed(snapshot, (s) => {
    const e = find(s, (e) => e.agent === "agent-a");
    e.state = "waiting";
    delete e.lease_id;
    delete e.reserved_until;
  }).workflow;
  setup().backup.restore({ ...withLease, workflow: waiting }, CHANNEL, T0 + 20);
});

test("restore checks a future-dated snapshot for two review holds at now, and its time bounds at the export time", () => {
  // The restore runs at NOW (refused() and the restores below). The snapshot says it is 5 minutes later.
  const NOW = T0 + 20;
  const legacy = setup();
  good(legacy.desk.take(CHANNEL, "agent-r", { key: "review", kind: "review", modules: [], pr: 9 }, T0));
  const base = { ...legacy.backup.export(CHANNEL, T0 + 10), workflow: reviews().workflow };
  const crafted = (lease, entry) =>
    changed(base, (s) => {
      s.exported_ms = NOW + 300_000;
      Object.assign(
        s.leases.find((l) => l.key === "review"),
        { expires_ms: lease },
      );
      const e = find(s, (e) => e.agent === "agent-a");
      if (entry.reserved !== undefined) e.reserved_until = entry.reserved;
      else {
        delete e.reserved_until;
        Object.assign(e, { state: "active", taken_at: T0, hard_limit: T0 + 5_400_000, expires_at: entry.active });
      }
    });
  const cases = {
    "both live until just before the export time (active entry)": [NOW + 299_000, { active: NOW + 299_000 }],
    "legacy lease live at the export time, active entry live only at now": [NOW + 400_000, { active: NOW + 299_000 }],
    "active entry live at the export time, legacy lease live only at now": [NOW + 299_000, { active: NOW + 400_000 }],
    "legacy lease live at the export time, reservation live only at now": [NOW + 400_000, { reserved: NOW + 30_000 }],
    "both live only at now (reservation)": [NOW + 299_000, { reserved: NOW + 30_000 }],
  };
  for (const [why, [lease, entry]] of Object.entries(cases)) refused(crafted(lease, entry), why);
  // The reservation bound uses the export time, the clock that wrote it (#224): past the export time + the window
  // is refused, and a reservation inside the clock skew restores.
  refused(crafted(NOW - 1, { reserved: NOW + 360_001 }), "reservation longer than the window at the export time");
  setup().backup.restore(crafted(NOW - 1, { reserved: NOW + 120_000 }), CHANNEL, NOW);

  // The same future-dated snapshot restores if the legacy lease expired before now: only one review hold is live.
  setup().backup.restore(crafted(NOW - 1, { active: NOW + 400_000 }), CHANNEL, NOW);
  setup().backup.restore(crafted(NOW - 1, { reserved: NOW + 30_000 }), CHANNEL, NOW);
  // A normal snapshot (export time before now) with the legacy lease expired still restores.
  setup().backup.restore(
    changed(crafted(T0 + 5, { reserved: T0 + 60_000 }), (s) => (s.exported_ms = T0 + 10)),
    CHANNEL,
    NOW + 120_000,
  );
});

test("restore refuses a queue entry with an agent that is not an agent id", () => {
  const snapshot = reviews();
  for (const agent of ["", "all", "github:sam", "Agent A"])
    refused(
      changed(snapshot, (s) => (s.workflow.entries[1].agent = agent)),
      `agent ${JSON.stringify(agent)}`,
    );
});

test("restore takes a github: holder only on an issue work lease with no modules, lane or pick", () => {
  const f = setup();
  const takes = [
    { key: "coordinator:main", kind: "coordinator", modules: [], pr: null },
    { key: "file:src/a.ts", kind: "file", modules: [], pr: null },
    { key: "review", kind: "review", modules: [], pr: 9 },
    { key: "issue:3", kind: "research", modules: [], pr: null },
    { key: "issue:4", kind: "work", modules: ["cli"], pr: null },
  ];
  for (const take of takes) good(f.desk.take(CHANNEL, "agent", take, T0));
  const input = { op: "take", key: "issue:7", holder: "github:sam", pr: 12, branch: "fix/bridge" };
  good(bridgeLease(f.desk, { channel: CHANNEL, input }, caller("bridge-bot", "bridge"), T0 + 1));
  const snapshot = f.backup.export(CHANNEL, T0 + 10);
  setup().backup.restore(snapshot, CHANNEL, T0 + 20);

  for (const { key } of takes) {
    const row = changed(snapshot, (s) => (s.leases.find((l) => l.key === key).holder = "github:sam"));
    refused(row, `github: holder on the lease row ${key}`);
    const message = changed(snapshot, (s) => {
      const m = s.messages.find((m) => m.kind === "lease" && JSON.parse(m.extra).key === key);
      m.extra = JSON.stringify({ ...JSON.parse(m.extra), holder: "github:sam" });
    });
    refused(message, `github: holder in the lease message of ${key}`);
  }
  const bridge = (s) => s.leases.find((l) => l.key === "issue:7");
  refused(
    changed(snapshot, (s) => (bridge(s).pick = "pick-1234")),
    "bridge lease with a pick",
  );
  refused(
    changed(snapshot, (s) => (bridge(s).lane = "fast")),
    "bridge lease with a lane",
  );
});

test("restore refuses active queue leases outside the time bounds of next and heartbeat", () => {
  const f = setup();
  queue(f, merge(1));
  queue(f, { op: "next", kind: "merge", base: "main" });
  queue(f, review(5, "h1"), "agent-b");
  queue(f, { op: "next", kind: "review", pr: 5 }, "agent-b");
  const snapshot = f.backup.export(CHANNEL, T0 + 10);
  setup().backup.restore(snapshot, CHANNEL, T0 + 20);
  const active = (kind) => (s) => find(s, (e) => e.kind === kind);
  const changes = {
    "merge hard limit of 90 minutes": (s) => (active("merge")(s).hard_limit = T0 + 5_400_000),
    "review expiry past the heartbeat window": (s) => (active("review")(s).expires_at = T0 + 3_000_000),
    "expiry before the take": (s) => (active("merge")(s).expires_at = T0 - 1),
    "hard limit before the take": (s) => Object.assign(active("review")(s), { hard_limit: T0 - 1, expires_at: T0 - 1 }),
  };
  for (const [why, change] of Object.entries(changes))
    refused(
      changed(snapshot, (s) => change(s)),
      why,
    );
});

test("restore refuses an after cycle across merge entries", () => {
  const f = setup();
  queue(f, merge(1, { after: [2] }));
  queue(f, merge(2, { after: [3] }), "agent-b");
  queue(f, merge(3), "agent-c");
  const snapshot = f.backup.export(CHANNEL, T0 + 10);
  setup().backup.restore(snapshot, CHANNEL, T0 + 20);
  const pr = (s, n) => find(s, (e) => e.pr === n);
  refused(
    changed(snapshot, (s) => (pr(s, 2).after = [1])),
    "two-entry cycle",
  );
  refused(
    changed(snapshot, (s) => (pr(s, 3).after = [1])),
    "three-entry cycle",
  );
});

test("restore refuses entry id 0 and a serial at the safe integer limit", () => {
  const snapshot = reviews();
  refused(
    changed(snapshot, (s) => (s.workflow.entries[0].id = 0)),
    "id 0",
  );
  refused(
    changed(snapshot, (s) => (s.workflow.serial = Number.MAX_SAFE_INTEGER)),
    "serial at the limit",
  );
});

test("a full valid state restores and exports the same", () => {
  const f = setup();
  queue(f, { op: "rules", kind: "review", review_limit: 3, reason: "more reviews" }, "admin-a", "admin");
  queue(f, review(10, "h1"));
  queue(f, { op: "next", kind: "review", pr: 10 });
  queue(f, review(11, "h2"), "agent-b");
  queue(f, review(10, "h3"), "agent-c");
  queue(f, merge(1), "agent-d");
  queue(f, { op: "next", kind: "merge", base: "main" }, "agent-d");
  queue(f, merge(4, { after: [5] }), "agent-e");
  queue(f, merge(5), "agent-f");
  queue(f, { op: "cancel", kind: "merge", pr: 5, head: HEAD, base: "main" }, "agent-f");
  const fix = { op: "priority", kind: "merge", pr: 4, head: HEAD, base: "main", priority: "fix-hold", reason: "fix" };
  queue(f, fix, "admin-a", "admin");
  queue(f, { op: "hold", kind: "merge", hold: true, reason: "release freeze" }, "admin-a", "admin");
  good(f.desk.take(CHANNEL, "agent-g", { key: "issue:20", kind: "work", modules: ["cli"], pr: null }, T0));
  const input = { op: "take", key: "issue:7", holder: "github:sam", pr: 12, branch: "fix/bridge" };
  good(bridgeLease(f.desk, { channel: CHANNEL, input }, caller("bridge-bot", "bridge"), T0 + 1));

  const snapshot = f.backup.export(CHANNEL, T0 + 10);
  assert.deepEqual(
    snapshot.workflow.entries.map((e) => [e.kind, e.pr, e.state, e.priority, e.left_unmerged]),
    [
      ["merge", 4, "waiting", "fix-hold", [5]],
      ["review", 10, "active", "normal", undefined],
      ["review", 11, "reserved", "normal", undefined],
      ["review", 10, "waiting", "normal", undefined],
      ["merge", 1, "active", "normal", undefined],
    ],
  );
  const target = setup();
  target.backup.restore(snapshot, CHANNEL, T0 + 20);
  assert.deepEqual(target.backup.export(CHANNEL, T0 + 10), snapshot);
  const list = (x) => queue(x, { op: "list", kind: "merge" }, "agent-a", "worker", T0 + 20);
  assert.deepEqual(list(target), list(f));
});
