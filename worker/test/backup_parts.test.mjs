// Snapshots in parts for a channel over the 8 MiB limit use local SQLite; Cloudflare Durable Objects transaction API and issue #630.

import assert from "node:assert/strict";
import { test } from "node:test";
import { ChannelBackup, MAX_BACKUP_BYTES } from "../dist/backup.js";
import { RETENTION_MS } from "../dist/protocol.js";
import { append, channel, cut, exportParts, largeChannel } from "./support/backup.mjs";

const CHANNEL = "example/test";
const T0 = Date.parse("2026-11-01T00:00:00.000Z");
const source = largeChannel(CHANNEL, T0);

function small(count = 3) {
  const made = channel();
  for (let n = 1; n <= count; n += 1) append(made.log, CHANNEL, n, T0 + n);
  return made;
}

function assertEmpty(target, why) {
  assert.equal(target.log.lastSeq(), 0, why);
  assert.equal(target.log.channelName(), null, why);
  assert.deepEqual(target.db.sql.exec("SELECT * FROM messages").toArray(), [], why);
  assert.deepEqual(target.leases.list(T0).leases, [], why);
}

function staged(target) {
  return target.db.sql.exec("SELECT name FROM sqlite_master WHERE name LIKE 'restore_%'").toArray().length;
}

test("a snapshot over the limit is refused with its size and the limit", () => {
  assert.throws(
    () => source.backup.export(CHANNEL, T0 + 1),
    (error) => {
      assert.equal(error.code, "backup_too_large");
      const [size, limit] = error.message.match(/[0-9]{4,}/g).map(Number);
      assert.equal(limit, MAX_BACKUP_BYTES);
      // The count is a lower bound: more than the bodies, and not more than the real size.
      assert.ok(size > 1100 * 8000 && size < 1100 * 8400, String(size));
      return true;
    },
  );
});

test("the parts of a channel over the limit restore all messages, nonces, leases and the hold", () => {
  const large = largeChannel(CHANNEL, T0);
  // A message and a lease that arrive during the export are not in the snapshot.
  const parts = exportParts(large.backup, CHANNEL, T0 + 1, () => {
    append(large.log, CHANNEL, 2000, T0 + 2);
    large.leases.take({ key: "issue:21", kind: "work", holder: "agent", modules: [], pr: null }, T0 + 2);
  });
  assert.ok(parts.length >= 3, String(parts.length));
  for (const part of parts) assert.ok(JSON.stringify(part).length < MAX_BACKUP_BYTES);
  assert.equal(
    parts.reduce((count, part) => count + part.messages.length, 0),
    1100,
  );
  const target = channel();
  for (const [index, part] of parts.entries()) {
    assertEmpty(target, `before part ${index + 1}`);
    const wanted = index + 1 < parts.length ? { restored: false, after: part.messages.at(-1).seq } : { restored: true };
    assert.deepEqual(target.backup.restore(part, "EXAMPLE/TEST", T0 + 3), wanted);
  }
  assert.equal(staged(target), 0);
  assert.equal(target.log.lastSeq(), 1100);
  // The same first part again: the messages, leases, hold and sequence state are those of the source.
  assert.deepEqual(target.backup.exportPart(CHANNEL, {}, T0 + 1), parts[0]);
  assert.deepEqual(exportParts(target.backup, CHANNEL, T0 + 1), parts);
  // The nonce of the first and of the last message still finds its message.
  for (const n of [1, 1100]) assert.equal(append(target.log, CHANNEL, n, T0 + 4).created, false);
  assert.equal(append(target.log, CHANNEL, 1101, T0 + 4).message.seq, 1101);
});

test("a part that is not the next part ends the restore and writes nothing", () => {
  const parts = cut(small().backup.export(CHANNEL, T0 + 10));
  const changes = {
    "a part is missing": [parts[0], parts[2]],
    "a part comes twice": [parts[0], parts[1], parts[1]],
    "a different export time": [parts[0], { ...parts[1], exported_ms: T0 + 11 }],
    "a different end": [parts[0], { ...parts[1], last_seq: 4 }],
    "a different channel": [parts[0], { ...parts[1], channel: "other/test" }],
    "no message": [parts[0], { ...parts[1], messages: [] }],
    "an unknown field": [parts[0], { ...parts[1], extra: 1 }],
    "a time that goes back": [parts[0], { ...parts[1], messages: [{ ...parts[1].messages[0], ts_ms: T0 }] }],
    "a nonce of an earlier part": [
      parts[0],
      parts[1],
      { ...parts[2], messages: [{ ...parts[2].messages[0], nonce: parts[0].messages[0].nonce }] },
    ],
  };
  for (const [why, list] of Object.entries(changes)) {
    const target = channel();
    for (const part of list.slice(0, -1)) assert.equal(target.backup.restore(part, CHANNEL, T0 + 20).restored, false);
    assert.throws(() => target.backup.restore(list.at(-1), CHANNEL, T0 + 20), why);
    assertEmpty(target, why);
    assert.equal(staged(target), 0, why);
    assert.throws(() => target.backup.restore(parts[1], CHANNEL, T0 + 20), /no restore is in progress/, why);
    // The same target takes a correct restore after the refusal.
    for (const part of parts) target.backup.restore(part, CHANNEL, T0 + 20);
    assert.equal(target.log.lastSeq(), 3, why);
  }
});

test("a complete snapshot of format 2 cannot stop before its last message", () => {
  const [first] = cut(small().backup.export(CHANNEL, T0 + 10));
  const target = channel();
  assert.throws(() => target.backup.restore({ ...first, format: 2 }, CHANNEL, T0 + 20), /invalid channel backup/);
  assertEmpty(target);
});

test("a channel that gets a message during the restore refuses the last part", () => {
  const parts = cut(small(2).backup.export(CHANNEL, T0 + 10));
  const target = channel();
  target.backup.restore(parts[0], CHANNEL, T0 + 20);
  append(target.log, CHANNEL, 77, T0 + 21);
  assert.throws(() => target.backup.restore(parts[1], CHANNEL, T0 + 22), /empty channel/);
  assert.equal(target.log.lastSeq(), 1);
  assert.equal(staged(target), 0);
  assert.throws(() => target.backup.restore(parts[0], CHANNEL, T0 + 23), /empty channel/);
});

test("a write failure in the last part leaves the channel empty", () => {
  const made = small(2);
  made.leases.take({ key: "issue:20", kind: "work", holder: "agent", modules: [], pr: null }, T0 + 5);
  const parts = cut(made.backup.export(CHANNEL, T0 + 10));
  const target = channel();
  target.backup.restore(parts[0], CHANNEL, T0 + 20);
  target.db.failOn = "INSERT INTO leases";
  assert.throws(() => target.backup.restore(parts[1], CHANNEL, T0 + 20), /storage write failed/);
  assertEmpty(target);
  assert.equal(staged(target), 0);
});

test("a new channel object does not keep the messages of a restore that stopped", () => {
  const parts = cut(small().backup.export(CHANNEL, T0 + 10));
  const target = channel();
  target.backup.restore(parts[0], CHANNEL, T0 + 20);
  assert.equal(staged(target), 2);
  const next = new ChannelBackup(target.db, target.log);
  assert.equal(staged(target), 0);
  assert.throws(() => next.restore(parts[1], CHANNEL, T0 + 21), /no restore is in progress/);
});

test("a request for a part that the log does not have is refused", () => {
  const made = small();
  const first = made.backup.exportPart(CHANNEL, {}, T0 + 10);
  assert.equal(first.format, 3);
  assert.equal(first.messages.length, 3);
  const request = { after: 1, last_seq: 3, exported_ms: T0 + 10 };
  assert.deepEqual(
    made.backup.exportPart(CHANNEL, request, T0 + 11).messages.map(({ seq }) => seq),
    [2, 3],
  );
  for (const bad of [
    { ...request, after: 3 },
    { ...request, last_seq: 4 },
    { ...request, after: -1 },
    { after: 1 },
    { ...request, extra: 1 },
    [],
  ])
    assert.throws(() => made.backup.exportPart(CHANNEL, bad, T0 + 11), JSON.stringify(bad));
  // The retention removed the messages: the export says so, and gives no part with a gap.
  made.log.purge(T0 + RETENTION_MS + 100);
  assert.throws(() => made.backup.exportPart(CHANNEL, request, T0 + 12), /start the export again/);
});
