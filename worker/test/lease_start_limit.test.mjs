// Tests of the start limit of a PR take (NeoTech/agent-swarm#589; docs/protocol.md, section 8): a `file:pr/<N>` take with `start_within_s` ends at that time unless its holder confirms it with `started: true`. On node:sqlite with a test clock, and once through Miniflare.

import { test } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { ChannelBackup } from "../dist/backup.js";
import { internalLease } from "../dist/commands.js";
import { LeaseDesk } from "../dist/lease_desk.js";
import { parseTakeBody } from "../dist/lease_rules.js";
import { LeaseTable } from "../dist/lease_table.js";
import { MessageLog } from "../dist/log.js";
import { Recovery } from "../dist/recovery.js";
import { storage } from "./support/sqlite.mjs";
import { heartbeat, listLeases, release, startBroker, take } from "./support/broker.mjs";

const MIN = 60_000;
const T0 = Date.UTC(2026, 11, 23, 8, 0, 0);
const TIMES = { ttlMs: 15 * MIN, reviewLimitMs: 90 * MIN };
const CHANNEL = "example/start";
const KEY = "file:pr/42";

const pr = (holder, extra = {}) => ({ key: KEY, kind: "file", holder, modules: [], pr: 42, ...extra });
const unconfirmed = (holder) => pr(holder, { startWithinMs: 10 * MIN });
const confirm = (holder) => pr(holder, { started: true });
const issue = (holder) => ({ key: "issue:7", kind: "work", holder, modules: [], pr: null });
function table(db = storage()) {
  return new LeaseTable(db, TIMES, randomUUID);
}

test("a take that is not confirmed in time ends and a different agent gets the PR; the heartbeat cannot pass the limit", () => {
  const leases = table();
  const taken = leases.take(unconfirmed("agent-a"), T0);
  assert.equal(taken.status, "taken");
  assert.equal(taken.lease.start_ms, T0 + 10 * MIN);
  assert.equal(taken.lease.expires_ms, T0 + 10 * MIN, "the start limit comes before the TTL");
  for (const minute of [1, 5, 9]) {
    const beat = leases.heartbeat("agent-a", T0 + minute * MIN);
    assert.equal(beat.leases[0].expires_ms, T0 + 10 * MIN, `a heartbeat at minute ${minute} does not move the end`);
    // A plain take of the holder renews only up to the limit too, and a second limit does not move it.
    assert.equal(leases.take(pr("agent-a"), T0 + minute * MIN).lease.expires_ms, T0 + 10 * MIN);
    assert.equal(leases.take(unconfirmed("agent-a"), T0 + minute * MIN).lease.start_ms, T0 + 10 * MIN);
    assert.equal(leases.take(unconfirmed("agent-b"), T0 + minute * MIN).status, "held");
  }
  // A clock that is a little off: the limit is broker time only. One millisecond before it the lease is live.
  assert.equal(leases.list(T0 + 10 * MIN - 1).leases.length, 1);
  const end = leases.list(T0 + 10 * MIN);
  assert.deepEqual([end.expired.map((l) => l.key), end.leases], [[KEY], []]);
  assert.equal(leases.take(unconfirmed("agent-b"), T0 + 10 * MIN).status, "taken");
});

test("a confirmed take stays under the heartbeat rule; a repeated confirmation is a plain renewal", () => {
  const leases = table();
  leases.take(unconfirmed("agent-a"), T0);
  const started = leases.take(confirm("agent-a"), T0 + 9 * MIN);
  assert.equal(started.status, "started");
  assert.deepEqual([started.lease.start_ms, started.lease.expires_ms], [null, T0 + 24 * MIN]);
  for (let minute = 10; minute <= 120; minute += 10) leases.heartbeat("agent-a", T0 + minute * MIN);
  assert.equal(leases.list(T0 + 134 * MIN).leases[0]?.holder, "agent-a", "the lease lives while the heartbeat runs");
  assert.equal(leases.take(confirm("agent-a"), T0 + 134 * MIN).status, "renewed");
  // A later take with a start limit does not add one to a confirmed lease.
  assert.equal(leases.take(unconfirmed("agent-a"), T0 + 135 * MIN).lease.start_ms, null);
  assert.equal(leases.take(unconfirmed("agent-b"), T0 + 135 * MIN).status, "held");
  // Without a heartbeat the confirmed lease ends after the TTL, as today.
  assert.equal(leases.list(T0 + 150 * MIN).leases.length, 0);
});

test("a late confirmation or one of a different agent makes no lease and changes none", () => {
  const leases = table();
  leases.take(unconfirmed("agent-a"), T0);
  assert.equal(leases.take(confirm("agent-a"), T0 + 10 * MIN).status, "not_found", "the take ended");
  assert.equal(leases.list(T0 + 10 * MIN).leases.length, 0, "no new lease");
  leases.take(unconfirmed("agent-b"), T0 + 11 * MIN);
  const theirs = leases.take(confirm("agent-a"), T0 + 12 * MIN);
  assert.deepEqual([theirs.status, theirs.lease.holder, theirs.lease.start_ms], ["held", "agent-b", T0 + 21 * MIN]);
  assert.equal(leases.take(confirm("agent-c"), T0 + 12 * MIN).status, "held");
});

test("an old client sends no field: the take has no limit and keeps the behaviour of today", () => {
  const leases = table();
  const taken = leases.take(pr("agent-a"), T0).lease;
  assert.deepEqual([taken.start_ms, taken.expires_ms], [null, T0 + 15 * MIN]);
  for (let minute = 10; minute <= 60; minute += 10) leases.heartbeat("agent-a", T0 + minute * MIN);
  assert.equal(leases.list(T0 + 74 * MIN).leases.length, 1);
  // A lease with no limit needs no confirmation: a confirmation is a plain renewal.
  assert.equal(leases.take(confirm("agent-a"), T0 + 74 * MIN).status, "renewed");
});

test("a lease table of an older broker gets the column, and its rows have no limit", () => {
  const db = storage();
  db.sql.exec(
    "CREATE TABLE leases (key TEXT PRIMARY KEY, kind TEXT NOT NULL, holder TEXT NOT NULL, lease_id TEXT NOT NULL, modules TEXT NOT NULL, pr INTEGER, taken_ms INTEGER NOT NULL, expires_ms INTEGER NOT NULL, hard_ms INTEGER, lane TEXT, pick TEXT, branch TEXT)",
  );
  db.sql.exec(
    "INSERT INTO leases VALUES (?, 'file', 'agent-a', 'old-lease-0001', '[]', 42, ?, ?, NULL, NULL, NULL, NULL)",
    KEY,
    T0,
    T0 + 15 * MIN,
  );
  const leases = table(db);
  assert.equal(leases.list(T0).leases[0].start_ms, null);
  assert.equal(leases.heartbeat("agent-a", T0 + 10 * MIN).leases[0].expires_ms, T0 + 25 * MIN);
});

test("the take body: only a file:pr/<N> key has the fields, not both, and the limit is 60 to 3600 seconds", () => {
  const body = (extra, key = KEY, kind = "file") => parseTakeBody(JSON.stringify({ key, kind, pr: 42, ...extra }));
  assert.equal(body({ start_within_s: 600 }).value.startWithinMs, 600_000);
  assert.equal(body({ started: true }).value.started, true);
  assert.deepEqual(body({}).value, { key: KEY, kind: "file", modules: [], pr: 42, branch: null });
  const refused = [
    [{ start_within_s: 600 }, "issue:42", "work"],
    [{ start_within_s: 600 }, "review", "review"],
    [{ started: true }, "file:cli/src/a.rs", "file"],
    [{ start_within_s: 600, started: true }],
    [{ start_within_s: 59 }],
    [{ start_within_s: 3601 }],
    [{ start_within_s: 600.5 }],
    [{ start_within_s: "600" }],
    [{ started: false }],
  ];
  for (const [extra, key, kind] of refused) assert.equal(body(extra, key, kind).ok, false, JSON.stringify(extra));
  // The Worker hands the fields to the channel object; a Worker of an older version sends neither.
  const command = (extra) => internalLease({ channel: CHANNEL, key: KEY, kind: "file", modules: [], pr: 42, ...extra });
  assert.equal(command({ startWithinMs: 600_000 }).take.startWithinMs, 600_000);
  assert.equal(command({ started: true }).take.started, true);
  assert.equal(command({}).take.startWithinMs, undefined);
  assert.equal(command({ started: "yes" }), null);
});

test("the take message names the limit, the confirmation is one message, and the answer has start_limit", () => {
  const db = storage();
  const desk = new LeaseDesk(db, new MessageLog(db), TIMES);
  const input = { key: KEY, kind: "file", modules: [], pr: 42, branch: null };
  const taken = desk.take(CHANNEL, "agent-a", { ...input, startWithinMs: 10 * MIN }, T0);
  assert.equal(taken.status, 201);
  assert.equal(taken.body.start_limit, new Date(T0 + 10 * MIN).toISOString());
  assert.match(taken.messages[0].body, /^agent-a took file:pr\/42 \(file\), linked to pull request 42, to start by /);
  const started = desk.take(CHANNEL, "agent-a", { ...input, started: true }, T0 + MIN);
  assert.equal(started.status, 200);
  assert.equal(started.body.start_limit, undefined);
  assert.deepEqual(
    started.messages.map((m) => m.body),
    ["agent-a started file:pr/42, linked to pull request 42"],
  );
  const late = desk.take(CHANNEL, "agent-b", { ...input, key: "file:pr/43", pr: 43, started: true }, T0 + MIN);
  assert.deepEqual([late.status, late.body.error.code, late.messages.length], [404, "not_found", 0]);
  // A token at its lease limit gets the same answer: the confirmation is not a new lease.
  const atLimit = desk.take(CHANNEL, "agent-a", { ...input, key: "file:pr/43", pr: 43, started: true }, T0 + MIN, 1);
  assert.deepEqual([atLimit.status, atLimit.body.error.code], [404, "not_found"]);
});

test("an outage does not move the start limit, as it does not move the review limit", () => {
  const db = storage();
  const leases = table(db);
  leases.take(unconfirmed("agent-a"), T0);
  leases.take(issue("agent-a"), T0);
  const recovery = new Recovery(db);
  const expiry = (key) => db.sql.exec("SELECT expires_ms FROM leases WHERE key = ?", key).toArray()[0]?.expires_ms;
  recovery.begin("outage-0001", T0 + MIN);
  assert.equal(expiry(KEY), T0 + 10 * MIN);
  assert.ok(expiry("issue:7") > T0 + 60 * MIN, "a lease with no limit gets the grace");
  recovery.end("outage-0001", T0 + 5 * MIN);
  assert.equal(expiry(KEY), T0 + 10 * MIN);
});

test("a backup keeps the start limit; a lease with no limit has no field; a bad limit is refused", () => {
  const source = storage();
  const sourceLog = new MessageLog(source);
  const leases = table(source);
  leases.take(unconfirmed("agent-a"), T0);
  leases.take(issue("agent-a"), T0);
  const snapshot = new ChannelBackup(source, sourceLog).export(CHANNEL, T0 + MIN);
  const byKey = Object.fromEntries(snapshot.leases.map((row) => [row.key, row]));
  assert.equal(byKey[KEY].start_ms, T0 + 10 * MIN);
  assert.equal("start_ms" in byKey["issue:7"], false, "the snapshot of a lease with no limit stays as before");
  const restore = (rows) => {
    const db = storage();
    const target = table(db);
    new ChannelBackup(db, new MessageLog(db)).restore({ ...snapshot, leases: rows }, CHANNEL, T0 + 2 * MIN);
    return target;
  };
  const restored = restore(snapshot.leases);
  assert.equal(restored.list(T0 + 2 * MIN).leases.find((l) => l.key === KEY).start_ms, T0 + 10 * MIN);
  assert.equal(restored.heartbeat("agent-a", T0 + 9 * MIN).leases[0].expires_ms, T0 + 10 * MIN);
  const bad = [
    [{ ...byKey["issue:7"], start_ms: T0 + 10 * MIN }],
    [{ ...byKey[KEY], start_ms: T0 + 5 * MIN }],
    [{ ...byKey[KEY], start_ms: T0 + 2 * 60 * MIN }],
  ];
  for (const rows of bad) assert.throws(() => restore(rows), JSON.stringify(rows));
});

test("through the broker: take, heartbeat, confirmation, a late confirmation and the list", async (t) => {
  const mf = await startBroker();
  t.after(() => mf.dispose());
  const body = { key: KEY, kind: "file", pr: 42 };
  const taken = await take(mf, "agent-a", { ...body, start_within_s: 600 });
  assert.equal(taken.status, 201, JSON.stringify(taken.body));
  const limit = Date.parse(taken.body.start_limit);
  assert.ok(Math.abs(limit - Date.parse(taken.body.taken_at) - 10 * MIN) < 1000);
  assert.equal(Date.parse(taken.body.expires_at), limit);
  const beat = await heartbeat(mf, "agent-a");
  assert.equal(beat.body.leases[0].start_limit, taken.body.start_limit);
  assert.equal(beat.body.leases[0].expires_at, taken.body.expires_at);
  assert.equal((await take(mf, "agent-b", { ...body, started: true })).body.error.code, "lease_held");
  const started = await take(mf, "agent-a", { ...body, started: true });
  assert.deepEqual([started.status, started.body.start_limit], [200, undefined]);
  assert.ok(Date.parse(started.body.expires_at) > limit);
  assert.equal((await listLeases(mf, "agent-a")).body.leases[0].start_limit, undefined);
  assert.equal((await release(mf, "agent-a", KEY)).status, 200);
  const late = await take(mf, "agent-a", { ...body, started: true });
  assert.deepEqual([late.status, late.body.error.code], [404, "not_found"]);
  assert.equal((await listLeases(mf, "agent-a")).body.leases.length, 0);
  const bad = await take(mf, "agent-a", { key: "issue:42", kind: "work", start_within_s: 600 });
  assert.equal(bad.status, 400);
});
