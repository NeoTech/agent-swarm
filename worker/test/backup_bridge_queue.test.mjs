// Restore of bridge leases and of the queue state (NeoTech/agent-swarm#214, findings 1 and 5) on local SQLite; Cloudflare Durable Objects transaction API.

import assert from "node:assert/strict";
import { test } from "node:test";
import { ChannelBackup } from "../dist/backup.js";
import { bridgeLease } from "../dist/bridge_desk.js";
import { LeaseDesk } from "../dist/lease_desk.js";
import { MessageLog } from "../dist/log.js";
import { WorkflowDesk } from "../dist/workflow_desk.js";
import { fakeToken } from "./support/tokens.mjs";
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
function bridgeTake(f, holder, key, now) {
  const input = { op: "take", key, holder, pr: 12, branch: "fix/bridge" };
  return good(bridgeLease(f.desk, { channel: CHANNEL, input }, caller("bridge-bot", "bridge"), now));
}
function queue(f, input, agent = "agent-a", role = "worker", now = T0) {
  return f.workflow.run(CHANNEL, input, caller(agent, role), now);
}
function merge(pr, extra = {}) {
  return { op: "enqueue", kind: "merge", pr, head: HEAD, base: "main", ...extra };
}

test("restore takes a bridge lease message and a live github: lease row", () => {
  const source = setup();
  good(source.desk.take(CHANNEL, "agent", { key: "issue:20", kind: "work", modules: ["cli"], pr: null }, T0));
  bridgeTake(source, "github:sam", "issue:7", T0 + 1);
  bridgeTake(source, "github:old-user", "issue:8", T0 + 2);
  const release = { op: "release", key: "issue:8", holder: "github:old-user", reason: "claim ended" };
  good(bridgeLease(source.desk, { channel: CHANNEL, input: release }, caller("bridge-bot", "bridge"), T0 + 3));
  const snapshot = source.backup.export(CHANNEL, T0 + 10);
  const holders = snapshot.messages.filter((m) => m.kind === "lease").map((m) => JSON.parse(m.extra).holder);
  assert.deepEqual(holders, ["agent", "github:sam", "github:old-user", "github:old-user"]);
  assert.deepEqual(
    snapshot.leases.map((row) => row.holder),
    ["agent", "github:sam"],
  );

  const target = setup();
  target.backup.restore(snapshot, CHANNEL, T0 + 20);
  assert.deepEqual(target.log.replay(0, 100, T0 + 20).messages, source.log.replay(0, 100, T0 + 20).messages);
  const leases = good(target.desk.list(CHANNEL, T0 + 20)).leases;
  assert.deepEqual(
    leases.map((l) => [l.key, l.holder, l.pr, l.branch]),
    [
      ["issue:20", "agent", undefined, undefined],
      ["issue:7", "github:sam", 12, "fix/bridge"],
    ],
  );
  // The restored bridge lease still blocks a coor agent.
  const refused = target.desk.take(
    CHANNEL,
    "agent-b",
    { key: "issue:7", kind: "work", modules: [], pr: null },
    T0 + 21,
  );
  assert.equal(refused.status, 409);
});

test("restore still refuses a holder that is neither an agent id nor github:<login>", () => {
  const source = setup();
  bridgeTake(source, "github:sam", "issue:7", T0);
  const snapshot = source.backup.export(CHANNEL, T0 + 10);
  for (const holder of ["github:", "github:Sam", "gitlab:sam", "github:sam/x", "all"]) {
    const row = structuredClone(snapshot);
    row.leases[0].holder = holder;
    assert.throws(() => setup().backup.restore(row, CHANNEL, T0 + 20), /invalid channel backup/);
    const message = structuredClone(snapshot);
    const extra = JSON.parse(message.messages[0].extra);
    message.messages[0].extra = JSON.stringify({ ...extra, holder });
    assert.throws(() => setup().backup.restore(message, CHANNEL, T0 + 20), /invalid channel backup/);
  }
});

test("restore keeps the merge hold, --after and the active merge slot", () => {
  const source = setup();
  good(queue(source, merge(1)));
  good(queue(source, merge(2, { after: [1] }), "agent-b"));
  good(queue(source, merge(3), "agent-c"));
  const active = good(queue(source, { op: "next", kind: "merge", base: "main" }));
  assert.equal(active.pr, 1);
  good(queue(source, { op: "hold", kind: "merge", hold: true, reason: "release freeze" }, "admin-a", "admin"));
  const snapshot = source.backup.export(CHANNEL, T0 + 10);
  assert.equal(snapshot.format, 2);
  assert.deepEqual(snapshot.workflow.manual, { hold: true, reason: "release freeze" });

  const target = setup();
  target.backup.restore(snapshot, CHANNEL, T0 + 20);
  const list = good(queue(target, { op: "list", kind: "merge" }, "agent-a", "worker", T0 + 20));
  assert.deepEqual(list.hold, { hold: true, reason: "release freeze" });
  assert.deepEqual(
    list.entries.map((e) => [e.pr, e.state, e.after]),
    [
      [1, "active", undefined],
      [2, "waiting", [1]],
      [3, "waiting", undefined],
    ],
  );
  // The one-merge-per-base slot stays taken: a second agent gets no merge lease while PR 1 merges.
  const second = queue(target, { op: "next", kind: "merge", base: "main" }, "agent-c", "worker", T0 + 21);
  assert.equal(second.body.error.code, "lease_held");
  // The holder of the active merge keeps its lease id, and the hold still stops it.
  const check = { op: "check", kind: "merge", pr: 1, head: HEAD, base: "main", lease_id: active.lease_id };
  assert.equal(queue(target, check, "agent-a", "worker", T0 + 21).body.error.code, "merge_hold");
});

test("a format 1 snapshot still restores, with an empty queue", () => {
  const source = setup();
  good(queue(source, { op: "hold", kind: "merge", hold: true, reason: "release freeze" }, "admin-a", "admin"));
  const snapshot = source.backup.export(CHANNEL, T0 + 10);
  delete snapshot.workflow;
  snapshot.format = 1;
  const target = setup();
  target.backup.restore(snapshot, CHANNEL, T0 + 20);
  assert.equal(target.log.lastSeq(), source.log.lastSeq());
  assert.deepEqual(good(queue(target, { op: "list", kind: "merge" }, "agent-a", "worker", T0 + 20)).hold, {
    hold: false,
  });
  const mixed = structuredClone(snapshot);
  mixed.workflow = source.backup.export(CHANNEL, T0 + 10).workflow;
  assert.throws(() => setup().backup.restore(mixed, CHANNEL, T0 + 20), /invalid channel backup/);
});

test("a bad queue state fails before any restore write", () => {
  const source = setup();
  good(queue(source, merge(1)));
  good(queue(source, merge(2, { after: [1] }), "agent-b"));
  good(queue(source, { op: "next", kind: "merge", base: "main" }));
  good(queue(source, { op: "hold", kind: "merge", hold: true, reason: "release freeze" }, "admin-a", "admin"));
  const snapshot = source.backup.export(CHANNEL, T0 + 10);
  const changes = [
    (w) => delete w.manual,
    (w) => (w.extra = 1),
    (w) => (w.manual.reason = fakeToken()),
    (w) => (w.manual.hold = false),
    (w) => (w.rules.review_limit = 0),
    (w) => (w.serial = 0),
    (w) => (w.entries[0].agent = "github:sam"),
    (w) => (w.entries[0].key = "merge:other"),
    (w) => (w.entries[0].head = "not-a-sha"),
    (w) => (w.entries[0].expires_at = w.entries[0].hard_limit + 1),
    (w) => delete w.entries[0].lease_id,
    (w) => (w.entries[1].state = "active"),
    (w) => (w.entries[1].after = [2]),
    (w) => (w.entries[1].left_unmerged = [9]),
    (w) => (w.entries[1].pr = 1),
    (w) => (w.entries[1].secret = "x"),
    (w) => (w.entries[0].priority = "fix-hold"),
    (w) => (w.entries = Array.from({ length: 11 }, () => w.entries[1])),
  ];
  for (const change of changes) {
    const copy = structuredClone(snapshot);
    change(copy.workflow);
    const target = setup();
    assert.throws(() => target.backup.restore(copy, CHANNEL, T0 + 20), /invalid channel backup/, String(change));
    assert.equal(target.log.lastSeq(), 0);
    assert.equal(target.log.channelName(), null);
    assert.equal(target.db.sql.exec("SELECT COUNT(*) AS n FROM workflow_state").toArray()[0].n, 0);
  }
});

test("restore refuses a target that has a merge hold or a queue entry", () => {
  const snapshot = setup().backup.export(CHANNEL, T0);
  const held = setup();
  good(queue(held, { op: "hold", kind: "merge", hold: true, reason: "release freeze" }, "admin-a", "admin"));
  // The hold event made the log nonempty: clear it to test the queue check alone.
  held.db.sql.exec("DELETE FROM messages");
  held.db.sql.exec("DELETE FROM meta");
  assert.throws(() => held.backup.restore(snapshot, CHANNEL, T0 + 1), /empty channel/);
  const listed = setup();
  // A plain list writes the default queue state. That target is still empty.
  good(queue(listed, { op: "list", kind: "merge" }));
  listed.backup.restore(snapshot, CHANNEL, T0 + 1);
});
