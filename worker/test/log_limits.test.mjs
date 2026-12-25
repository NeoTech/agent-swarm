// The limits of the numbers and the times of a restored snapshot, and the repair of a channel that is past them (worker/src/log_limits.ts, worker/src/queue_serials.ts, NeoTech/agent-swarm#642) on local SQLite; Cloudflare Durable Objects transaction API.

import assert from "node:assert/strict";
import { test } from "node:test";
import { ChannelBackup } from "../dist/backup.js";
import { exportWorkflow, parseWorkflowState } from "../dist/backup_workflow.js";
import { ConsoleDesk } from "../dist/console_desk.js";
import { LeaseDesk } from "../dist/lease_desk.js";
import { MessageLog } from "../dist/log.js";
import { CLOCK_SKEW_MS, MAX_COUNTER, SEQ_RESTART } from "../dist/log_limits.js";
import { RETENTION_MS } from "../dist/protocol.js";
import { WorkflowDesk } from "../dist/workflow_desk.js";
import { storage } from "./support/sqlite.mjs";
import { T0 as TRAIN_T0, trainFixture } from "./support/train.mjs";

const CHANNEL = "example/test";
const T0 = Date.parse("2026-11-01T00:00:00.000Z");
const TIMES = { ttlMs: 900_000, reviewLimitMs: 5_400_000 };
const FAR = 8.64e15;
const TOP = Number.MAX_SAFE_INTEGER;
const HEAD = "a".repeat(40);
const caller = { agent: "agent-a", role: "worker", actor: "agent-a", limits: null, token: null };

function open(db) {
  const log = new MessageLog(db);
  return { db, log, desk: new LeaseDesk(db, log, TIMES), backup: new ChannelBackup(db, log) };
}
let nonces = 0;
const input = (body, extra = {}) => ({
  channel: CHANNEL,
  from: "agent-a",
  to: "agent-b",
  body,
  nonce: `test-nonce-${++nonces}`,
  ...extra,
});
const meta = (db, key, value) => db.sql.exec("UPDATE meta SET num = ? WHERE key = ?", value, key);
const rows = (log, now = T0 + 10) => log.replay(0, 100, now).messages;

/** A channel with three messages; the third one is a reply to the first one. */
function source() {
  const f = open(storage());
  f.log.append(input("one", { nonce: "retry-key-001" }), T0);
  f.log.append(input("two"), T0 + 1);
  f.log.append(input("three", { reply_to: 1 }), T0 + 2);
  return f;
}

/** Move the numbers of a snapshot so that the last one is `last`. */
function moved(snapshot, last) {
  const copy = structuredClone(snapshot);
  const by = last - copy.last_seq;
  copy.last_seq = last;
  copy.purged_through += by;
  for (const row of copy.messages) row.seq += by;
  return copy;
}

test("a restore takes the numbers and times up to the limits, and the channel goes on", () => {
  const snapshot = source().backup.export(CHANNEL, T0 + 10);
  const top = moved(snapshot, MAX_COUNTER);
  top.last_ts = top.exported_ms + CLOCK_SKEW_MS;
  const f = open(storage());
  f.backup.restore(top, CHANNEL, T0 + 20);
  for (let n = 1; n <= 3; n++) assert.equal(f.log.append(input("next"), T0 + 20).message.seq, MAX_COUNTER + n);
  assert.equal(
    f.desk.take(CHANNEL, "agent-a", { key: "issue:1", kind: "work", modules: [], pr: null }, T0).status,
    201,
  );
});

test("a restore refuses a sequence, a time and a serial past the limits, and writes nothing", () => {
  const snapshot = source().backup.export(CHANNEL, T0 + 10);
  const time = (last_ts) => ({ ...structuredClone(snapshot), last_ts });
  const serial = structuredClone(snapshot);
  serial.workflow.serial = MAX_COUNTER + 1;
  const book = structuredClone(snapshot);
  book.workflow.train = { serial: MAX_COUNTER + 1, live: [] };
  for (const [why, bad] of [
    ["the sequence near the largest integer", moved(snapshot, TOP - 2)],
    ["the sequence one above the limit", moved(snapshot, MAX_COUNTER + 1)],
    ["the last time after the export", time(snapshot.exported_ms + CLOCK_SKEW_MS + 1)],
    ["the largest time", time(FAR)],
    ["the queue serial", serial],
    ["the train serial", book],
  ]) {
    const f = open(storage());
    assert.throws(() => f.backup.restore(bad, CHANNEL, T0 + 20), /invalid channel backup/, why);
    assert.deepEqual([f.log.lastSeq(), f.log.channelName()], [0, null], why);
  }
});

test("a channel with a sequence past the limit gets new numbers at the start and keeps each message", () => {
  const db = storage();
  const before = source();
  const kept = rows(before.log);
  // The state that an older broker stored: the last number is the largest one that it gave.
  const { messages } = moved(before.backup.export(CHANNEL, T0 + 10), TOP - 1);
  open(db);
  const desk = new ConsoleDesk(db, new MessageLog(db));
  assert.ok(desk);
  for (const row of messages)
    db.sql.exec(
      "INSERT INTO messages (seq, ts_ms, sender, recipient, body, nonce, kind, extra) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
      row.seq,
      row.ts_ms,
      row.sender,
      row.recipient,
      row.body,
      row.nonce,
      row.kind,
      row.extra === null ? null : JSON.stringify({ reply_to: TOP - 3 }),
    );
  for (const [key, num] of [
    ["last_seq", TOP - 1],
    ["last_ts", T0 + 2],
    ["purged_through", TOP - 4],
  ])
    db.sql.exec("INSERT INTO meta (key, num) VALUES (?, ?)", key, num);
  db.sql.exec("INSERT INTO meta (key, txt) VALUES ('channel', ?)", CHANNEL);
  db.sql.exec("INSERT INTO inbox_receipts VALUES ('agent-b', ?, ?, '[]')", TOP - 1, TOP - 3);
  db.sql.exec("INSERT INTO inbox_receipts VALUES ('agent-c', 7, 5, '[]')");

  const f = open(db);
  const plain = ({ seq, reply_to, ...rest }) => rest;
  assert.deepEqual(rows(f.log).map(plain), kept.map(plain));
  assert.deepEqual(
    rows(f.log).map((m) => [m.seq - SEQ_RESTART, m.reply_to === undefined ? null : m.reply_to - SEQ_RESTART]),
    [
      [1, null],
      [2, null],
      [3, 1],
    ],
  );
  // A reader with an old cursor sees the gap and gets each message.
  const page = f.log.replay(500, 100, T0 + 10);
  assert.deepEqual([page.messages.length, page.gap], [3, { from: 501, to: SEQ_RESTART }]);
  // A retry of a kept message stores nothing. New messages and leases work, and the snapshot restores.
  assert.equal(f.log.append(input("one", { nonce: "retry-key-001" }), T0 + 11).created, false);
  assert.equal(f.log.append(input("four"), T0 + 12).message.seq, SEQ_RESTART + 4);
  const taken = f.desk.take(CHANNEL, "agent-a", { key: "issue:1", kind: "work", modules: [], pr: null }, T0 + 13);
  assert.equal(taken.status, 201);
  const receipts = db.sql.exec("SELECT agent, delivered, read_seq FROM inbox_receipts ORDER BY agent").toArray();
  assert.deepEqual(
    receipts.map((r) => [r.agent, r.delivered, r.read_seq]),
    [
      ["agent-b", SEQ_RESTART + 3, SEQ_RESTART + 1],
      ["agent-c", 7, 5],
    ],
  );
  open(storage()).backup.restore(f.backup.export(CHANNEL, T0 + 20), CHANNEL, T0 + 20);
  // A second start changes nothing.
  assert.equal(open(db).log.lastSeq(), SEQ_RESTART + 5);
});

test("a channel with message times ahead of the clock gets the broker time again and deletes old messages", () => {
  const f = source();
  meta(f.db, "last_ts", FAR);
  f.db.sql.exec("UPDATE messages SET ts_ms = ? WHERE seq = 3", FAR);
  const now = T0 + 60_000;
  const next = f.log.append(input("four"), now).message;
  assert.equal(next.ts, new Date(now).toISOString());
  assert.deepEqual(
    rows(f.log, now).map((m) => Date.parse(m.ts)),
    [T0, T0 + 1, now, now],
    "a good time stays",
  );
  open(storage()).backup.restore(f.backup.export(CHANNEL, now), CHANNEL, now);
  const later = now + RETENTION_MS + 1;
  assert.equal(f.log.purge(later), 4);
  assert.deepEqual(rows(f.log, later), []);
});

test("a small clock difference moves no message time", () => {
  const f = source();
  meta(f.db, "last_ts", T0 + 2 * CLOCK_SKEW_MS);
  assert.equal(f.log.append(input("four"), T0).message.ts, new Date(T0 + 2 * CLOCK_SKEW_MS).toISOString());
});

test("a queue with a serial past the limit gets new entry numbers in the same order", () => {
  const db = storage();
  const f = open(db);
  const queue = () => new WorkflowDesk(db, f.log);
  const add = (pr) => {
    const enqueue = { op: "enqueue", kind: "merge", pr, head: HEAD, base: "main" };
    const answer = queue().run(CHANNEL, enqueue, caller, T0);
    assert.ok(answer.status < 300, JSON.stringify(answer.body));
    return answer.body.id;
  };
  for (const pr of [5, 4]) add(pr);
  const state = JSON.parse(String(db.sql.exec("SELECT body FROM workflow_state").toArray()[0].body));
  state.entries.forEach((e, i) => (e.id = TOP - 1 + i));
  state.serial = TOP;
  db.sql.exec("UPDATE workflow_state SET body = ?", JSON.stringify(state));
  assert.equal(add(3), 3);
  assert.deepEqual(
    queue()
      .snapshot()
      .entries.map((e) => [e.pr, e.id]),
    [
      [5, 1],
      [4, 2],
      [3, 3],
    ],
  );
});

test("a live train keeps its members when the serials get new numbers, and its times have limits", () => {
  const f = trainFixture();
  f.trainOn();
  for (const pr of [1, 2]) f.enqueue(pr);
  assert.ok(f.next().status < 300);
  const state = f.stored();
  const [train] = state.train.live;
  assert.ok(f.build(train, 2).status < 300);

  const far = f.stored();
  const [live] = far.train.live;
  const by = TOP - far.serial;
  for (const e of far.entries) Object.assign(e, { id: e.id + by, train: TOP });
  for (const m of live.members) m.entry += by;
  Object.assign(live, { id: TOP, serial: TOP });
  live.candidates[0].n = TOP;
  Object.assign(far, { serial: TOP });
  far.train.serial = TOP;
  f.write(far);
  const snapshot = exportWorkflow(f.store);
  parseWorkflowState(snapshot, TRAIN_T0);
  const [again] = snapshot.train.live;
  assert.deepEqual([snapshot.serial, snapshot.train.serial, again.id, again.serial], [2, 1, 1, 1]);
  assert.deepEqual(
    again.members.map((m) => [m.pr, m.entry]),
    [
      [1, 1],
      [2, 2],
    ],
  );

  for (const [why, change] of [
    ["the hard limit", (t) => (t.hard_limit = FAR)],
    ["the start deadline", (t) => (t.candidates[0].start_deadline = FAR)],
    ["the deadline", (t) => (t.candidates[0].deadline = FAR)],
    ["the candidate serial", (t) => (t.serial = MAX_COUNTER + 1)],
  ]) {
    const copy = structuredClone(snapshot);
    change(copy.train.live[0]);
    assert.throws(() => parseWorkflowState(copy, TRAIN_T0), /invalid channel backup/, why);
  }
});
