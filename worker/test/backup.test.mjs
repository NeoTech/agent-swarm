// Channel snapshot and atomic restore tests use local SQLite; Cloudflare Durable Objects transaction API and issue #20.

import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { test } from "node:test";
import { ChannelBackup } from "../dist/backup.js";
import { LeaseTable } from "../dist/lease_table.js";
import { MessageLog } from "../dist/log.js";
import { RETENTION_MS } from "../dist/protocol.js";
import { fakeToken } from "./support/tokens.mjs";
import { storage } from "./support/sqlite.mjs";

const CHANNEL = "example/test";
const T0 = Date.parse("2026-11-01T00:00:00.000Z");
function setup() {
  const db = storage();
  const log = new MessageLog(db);
  const leases = new LeaseTable(db, { ttlMs: 900_000, reviewLimitMs: 5_400_000 }, randomUUID);
  return { db, log, leases, backup: new ChannelBackup(db, log) };
}
function append(log, nonce = "retry-key-001") {
  return log.append({ channel: CHANNEL, from: "agent", to: "all", body: "message", nonce }, T0);
}
function take(leases) {
  return leases.take({ key: "issue:20", kind: "work", holder: "agent", modules: ["cli"], pr: null }, T0).lease;
}

test("snapshot restore preserves messages, nonce deduplication, sequence and original lease expiry", () => {
  const source = setup();
  const original = append(source.log).message;
  const lease = take(source.leases);
  // Credential tables and unrelated metadata must not enter a snapshot.
  source.db.sql.exec("CREATE TABLE credentials (secret TEXT)");
  source.db.sql.exec("INSERT INTO credentials VALUES (?)", fakeToken());
  const snapshot = source.backup.export(CHANNEL, T0 + 10);
  assert.deepEqual(Object.keys(snapshot).sort(), [
    "channel",
    "exported_ms",
    "format",
    "last_seq",
    "last_ts",
    "leases",
    "messages",
    "purged_through",
    "workflow",
  ]);
  assert.equal(snapshot.format, 2);
  const target = setup();
  target.backup.restore(snapshot, "EXAMPLE/TEST", T0 + 20);
  assert.deepEqual(target.log.replay(0, 100, T0 + 20).messages, [original]);
  assert.equal(append(target.log).created, false);
  assert.deepEqual(target.leases.list(T0 + 20).leases, [lease]);
  assert.equal(
    target.log.append({ channel: CHANNEL, from: "agent", to: "all", body: "next", nonce: "retry-key-002" }, T0 + 30)
      .message.seq,
    2,
  );
  assert.throws(() => target.backup.restore(snapshot, CHANNEL, T0 + 40), /empty channel/);
});

test("retention gaps and sequence survive a backup with no retained messages", () => {
  const source = setup();
  append(source.log);
  const now = T0 + RETENTION_MS + 1;
  const snapshot = source.backup.export(CHANNEL, now);
  assert.deepEqual([snapshot.messages.length, snapshot.last_seq, snapshot.purged_through], [0, 1, 1]);
  const target = setup();
  target.backup.restore(snapshot, CHANNEL, now);
  const page = target.log.replay(0, 10, now);
  assert.deepEqual([page.last_seq, page.gap], [1, { from: 1, to: 1 }]);
  assert.equal(
    target.log.append({ channel: CHANNEL, from: "agent", to: "all", body: "next", nonce: "retry-key-002" }, now).message
      .seq,
    2,
  );
  const used = setup();
  append(used.log);
  used.log.purge(now);
  assert.throws(() => used.backup.restore(snapshot, CHANNEL, now), /empty channel/);
});

test("invalid snapshots fail before any restore write", () => {
  const source = setup();
  append(source.log);
  take(source.leases);
  const snapshot = source.backup.export(CHANNEL, T0 + 1);
  const changes = [
    (copy) => {
      copy.channel = "other/test";
    },
    (copy) => {
      copy.format = 3;
    },
    (copy) => {
      copy.secret = "unexpected";
    },
    (copy) => {
      copy.messages[0].seq = 2;
    },
    (copy) => {
      copy.messages[0].body = fakeToken();
    },
    (copy) => {
      copy.messages[0].nonce = "bad";
    },
    (copy) => {
      copy.leases.push(copy.leases[0]);
    },
    (copy) => {
      copy.leases[0].expires_ms = -1;
    },
    (copy) => {
      copy.leases[0].modules = "[invalid";
    },
  ];
  for (const change of changes) {
    const target = setup();
    const copy = structuredClone(snapshot);
    change(copy);
    assert.throws(() => target.backup.restore(copy, CHANNEL, T0 + 2));
    assert.equal(target.log.lastSeq(), 0);
    assert.equal(target.log.channelName(), null);
    assert.deepEqual(target.leases.list(T0 + 2).leases, []);
  }
});

test("a restore write failure rolls back the log, sequence and leases", () => {
  const source = setup();
  append(source.log);
  take(source.leases);
  const snapshot = source.backup.export(CHANNEL, T0 + 1);
  const target = setup();
  target.db.failOn = "INSERT INTO leases";
  assert.throws(() => target.backup.restore(snapshot, CHANNEL, T0 + 2), /storage write failed/);
  assert.equal(target.log.lastSeq(), 0);
  assert.deepEqual(target.db.sql.exec("SELECT * FROM messages").toArray(), []);
  assert.equal(target.log.channelName(), null);
  target.backup.restore(snapshot, CHANNEL, T0 + 2);
  assert.equal(target.log.lastSeq(), 1);
});

test("backup restore preserves the operator mark and message retry identity", () => {
  const source = setup();
  const input = {
    channel: CHANNEL,
    from: "gh-123",
    to: "offline-agent",
    body: "operator message",
    nonce: "operator-retry-001",
    operator: { github_id: 123, login: "ExampleUser" },
  };
  const original = source.log.append(input, T0).message;
  const snapshot = source.backup.export(CHANNEL, T0 + 1);
  const target = setup();
  target.backup.restore(snapshot, CHANNEL, T0 + 2);
  assert.deepEqual(target.log.replay(0, 100, T0 + 2).messages, [original]);
  const retry = target.log.append(input, T0 + 3);
  assert.equal(retry.created, false);
  assert.deepEqual(retry.message.operator, input.operator);
  for (const invalid of [
    { github_id: 0, login: "ExampleUser" },
    { github_id: 123, login: "invalid user" },
    { github_id: 123, login: "ExampleUser", admin: true },
    { github_id: 123 },
  ]) {
    const altered = structuredClone(snapshot);
    altered.messages[0].extra = JSON.stringify(invalid);
    const empty = setup();
    assert.throws(() => empty.backup.restore(altered, CHANNEL, T0 + 2));
    assert.equal(empty.log.lastSeq(), 0);
  }
});

test("backup restore preserves a web console sender and retry key", () => {
  const source = setup();
  const input = {
    channel: CHANNEL,
    from: "web-console-operator",
    to: "all",
    body: "Check the build.",
    nonce: "web-backup-key",
  };
  const original = source.log.append(input, T0).message;
  const snapshot = source.backup.export(CHANNEL, T0 + 10);
  const target = setup();
  target.backup.restore(snapshot, CHANNEL, T0 + 20);
  assert.deepEqual(target.log.replay(0, 100, T0 + 20).messages, [original]);
  assert.equal(target.log.append(input, T0 + 30).created, false);
});

test("person metadata and explicit ack survive backup restore and nonce retries", () => {
  const source = setup();
  const message = source.log.append(
    { channel: CHANNEL, from: "agent", to: "all", body: "Check the build", nonce: "person-retry", human: true },
    T0,
  ).message;
  const ack = source.log.append(
    {
      channel: CHANNEL,
      from: "web-console-operator",
      to: "agent",
      kind: "ack",
      body: "",
      nonce: "receipt-retry",
      reply_to: message.seq,
    },
    T0 + 1,
  ).message;
  const target = setup();
  target.backup.restore(source.backup.export(CHANNEL, T0 + 2), CHANNEL, T0 + 3);
  assert.deepEqual(target.log.replay(0, 100, T0 + 3).messages, [message, ack]);
  assert.deepEqual(
    target.log.append(
      { channel: CHANNEL, from: ack.from, to: ack.to, body: "", nonce: ack.nonce, kind: "ack", reply_to: message.seq },
      T0 + 4,
    ),
    { message: ack, created: false },
  );
});

test("backup restore preserves a legacy colon sender without new appends", () => {
  const source = setup();
  append(source.log);
  const snapshot = source.backup.export(CHANNEL, T0 + 10);
  snapshot.messages[0].sender = "web-console:operator";
  const target = setup();
  target.backup.restore(snapshot, CHANNEL, T0 + 20);
  assert.equal(target.log.replay(0, 100, T0 + 20).messages[0].from, "web-console:operator");
});
