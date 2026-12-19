// Outage grace and manual claim reconciliation tests use local SQLite and generated lease IDs; issue #20.

import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { test } from "node:test";
import { Channel } from "../dist/channel_object.js";
import { LeaseTable } from "../dist/lease_table.js";
import { MessageLog } from "../dist/log.js";
import { Operations } from "../dist/operations.js";
import { Recovery } from "../dist/recovery.js";
import { storage } from "./support/sqlite.mjs";

const T0 = Date.parse("2026-11-01T00:00:00.000Z");
const CAP = 4 * 60 * 60_000;
function setup() {
  const db = storage();
  const log = new MessageLog(db);
  const leases = new LeaseTable(db, { ttlMs: 900_000, reviewLimitMs: 5_400_000 }, randomUUID);
  return { db, log, leases, recovery: new Recovery(db) };
}
function take(leases, key = "issue:20", kind = "work", pr = null) {
  return leases.take({ key, kind, holder: "agent", modules: [], pr }, T0).lease;
}
function expiry(db, key) {
  return db.sql.exec("SELECT expires_ms FROM leases WHERE key = ?", key).toArray()[0]?.expires_ms;
}

test("broker outage markers give measured grace once and survive a restart", () => {
  const { db, leases, recovery } = setup();
  const original = take(leases);
  recovery.begin("outage-0001", T0 + 100);
  assert.equal(recovery.active(), true);
  assert.equal(expiry(db, original.key), original.expires_ms + CAP);
  recovery.begin("outage-0001", T0 + 200);
  assert.equal(expiry(db, original.key), original.expires_ms + CAP);
  assert.throws(() => recovery.begin("outage-0002", T0 + 200), /already active/);
  const restarted = new Recovery(db);
  assert.equal(restarted.end("outage-0001", T0 + 60_100), 60_000);
  assert.equal(restarted.active(), false);
  assert.equal(expiry(db, original.key), original.expires_ms + 60_000);
  assert.equal(restarted.end("outage-0001", T0 + 100_000), 0);
  restarted.begin("outage-0001", T0 + 100_001);
  assert.equal(restarted.active(), false);
  assert.equal(expiry(db, original.key), original.expires_ms + 60_000);
  assert.throws(() => restarted.end("unknown-0001", T0 + 100_002), /unknown outage/);
});

test("grace caps at four hours and never passes the review hard limit", () => {
  const { db, leases, recovery } = setup();
  const work = take(leases);
  const review = take(leases, "review", "review", 42);
  recovery.begin("outage-0001", T0 + 10);
  assert.equal(expiry(db, "review"), review.hard_ms);
  assert.equal(recovery.end("outage-0001", T0 + CAP * 2), CAP);
  assert.equal(expiry(db, work.key), work.expires_ms + CAP);
  assert.equal(expiry(db, "review"), review.hard_ms);
});

test("outage grace excludes expired leases and does not revive a replaced lease", () => {
  const { db, leases, recovery } = setup();
  const old = take(leases);
  recovery.begin("outage-0001", old.expires_ms);
  assert.equal(expiry(db, old.key), old.expires_ms);
  assert.equal(recovery.end("outage-0001", old.expires_ms + 1000), 1000);
  assert.equal(leases.list(old.expires_ms + 1000).leases.length, 0);

  const newer = leases.take(
    { key: old.key, kind: "work", holder: "other", modules: [], pr: null },
    old.expires_ms + 2000,
  ).lease;
  recovery.begin("outage-0002", old.expires_ms + 2100);
  db.sql.exec("DELETE FROM leases WHERE key = ?", old.key);
  const replacement = leases.take(
    { key: old.key, kind: "work", holder: "third", modules: [], pr: null },
    old.expires_ms + 2200,
  ).lease;
  assert.notEqual(replacement.lease_id, newer.lease_id);
  recovery.end("outage-0002", old.expires_ms + 3100);
  assert.equal(expiry(db, old.key), replacement.expires_ms);
});

test("outage marker writes roll back as one transaction", () => {
  const { db, leases, recovery } = setup();
  const original = take(leases);
  db.failOn = "UPDATE leases SET expires_ms";
  assert.throws(() => recovery.begin("outage-0001", T0 + 100), /storage write failed/);
  assert.equal(recovery.active(), false);
  assert.equal(expiry(db, original.key), original.expires_ms);
});

test("an outage schedules lease expiry without external work", async () => {
  const scheduled = [];
  const channel = Object.assign(Object.create(Channel.prototype), {
    log: { oldestTs: () => null },
    desk: { nextExpiry: () => T0 + CAP },
    workflow: { nextExpiry: () => null },
    console: { nextExpiry: () => null, nextJobDeadline: () => null },
    runners: { nextExpiry: () => null },
    state: { storage: { getAlarm: async () => null, setAlarm: async (time) => scheduled.push(time) } },
  });
  await channel.scheduleAlarm(0, true);
  assert.deepEqual(scheduled, [T0 + CAP + 1]);
});

test("a failed manual recovery event keeps the outage marker active", async () => {
  const { db, log, leases } = setup();
  const operations = new Operations(db, log);
  const original = take(leases);
  operations.recovery.begin("outage-0001", T0 + 100);
  db.failOn = "INSERT INTO messages";
  const response = await operations.serve(
    "/recovery/end",
    { channel: "example/test", value: { id: "outage-0001" } },
    T0 + 200,
    () => assert.fail("a rolled back event must not be published"),
  );
  assert.equal(response.status, 409);
  assert.equal(operations.recovery.active(), true);
  assert.equal(expiry(db, original.key), original.expires_ms + CAP);
  assert.equal(log.lastSeq(), 0);
});

test("manual recovery checks authorization and logs the reminder only once", async () => {
  const { db, log, leases } = setup();
  const operations = new Operations(db, log);
  take(leases);
  operations.recovery.begin("outage-0001", T0 + 100);
  const command = { channel: "example/test", value: { id: "outage-0001" } };
  const messages = [];
  const refused = await operations.serve(
    "/recovery/end",
    command,
    T0 + 200,
    (m) => messages.push(m),
    () => false,
  );
  assert.equal(refused.status, 409);
  assert.equal(operations.recovery.active(), true);
  assert.equal(log.lastSeq(), 0);
  assert.equal((await operations.serve("/recovery/end", command, T0 + 200, (m) => messages.push(m))).status, 200);
  assert.equal((await operations.serve("/recovery/end", command, T0 + 300, (m) => messages.push(m))).status, 200);
  assert.equal(operations.recovery.active(), false);
  assert.equal(messages.length, 1);
  assert.equal(messages[0].event, "github_recovery_unavailable");
  assert.match(messages[0].body, /reconciliation is manual/);
});

test("an outage marker id with the form of a GitHub token is refused and not stored (#154)", async () => {
  const { db, log } = setup();
  const operations = new Operations(db, log);
  const id = `gho_${"a1".repeat(18)}`;
  const response = await operations.serve("/recovery/begin", { channel: "example/test", value: { id } }, T0, () => {});
  assert.equal(response.status, 409);
  assert.equal(operations.recovery.active(), false);
  assert.equal(operations.recovery.status(id), null);
  // A marker of this form from before the change can still end: the channel does not stay in outage mode.
  operations.recovery.begin(id, T0);
  const ended = await operations.serve("/recovery/end", { channel: "example/test", value: { id } }, T0 + 1, () => {});
  assert.equal(ended.status, 200);
  assert.equal(operations.recovery.active(), false);
});
