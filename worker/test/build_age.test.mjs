// A build slot lease has a hard age limit (NeoTech/agent-swarm#409): the heartbeat of an agent that forgets to release the slot stops renewing it; the list shows the age. Local SQLite for the table and the backup; workerd for the route. No Cloudflare account is used.

import assert from "node:assert/strict";
import { test, before, after } from "node:test";
import { ChannelBackup } from "../dist/backup.js";
import { LeaseDesk } from "../dist/lease_desk.js";
import { LeaseTable } from "../dist/lease_table.js";
import { MessageLog } from "../dist/log.js";
import { BUILD_LIMIT_MS, LEASE_TTL_MS, REVIEW_LIMIT_MS } from "../dist/protocol.js";
import { auth, startBroker } from "./support/broker.mjs";
import { storage } from "./support/sqlite.mjs";

const MIN = 60_000;
const T0 = Date.UTC(2026, 11, 10, 10, 0, 0);
const TIMES = { ttlMs: LEASE_TTL_MS, reviewLimitMs: REVIEW_LIMIT_MS };
const slot = (holder, key = "file:build/box-1/1") => ({ key, kind: "file", holder, modules: [], pr: null });
const table = () => {
  let n = 0;
  return new LeaseTable(storage(), TIMES, () => `lease-id-${String(++n).padStart(4, "0")}`);
};

test("the build limit is 3 hours", () => {
  assert.equal(BUILD_LIMIT_MS, 180 * MIN);
});

test("a build slot has a hard limit at the take; an issue lease has none", () => {
  const leases = table();
  const taken = leases.take(slot("w1"), T0);
  assert.equal(taken.lease.hard_ms, T0 + BUILD_LIMIT_MS);
  const issue = { key: "issue:5", kind: "work", holder: "w1", modules: [], pr: null };
  assert.equal(leases.take(issue, T0).lease.hard_ms, null);
});

test("a hot-file lease on a path under build/ is not a build slot: no hard limit at the take, none accepted at restore", () => {
  const leases = table();
  for (const key of ["file:build/Dockerfile", "file:build/box-1/1/main.rs", "file:build/box-1/0"]) {
    assert.equal(leases.take(slot("w1", key), T0).lease.hard_ms, null, key);
  }
  const db = storage();
  const log = new MessageLog(db);
  const desk = new LeaseDesk(db, log, TIMES);
  assert.equal(desk.take("example/test", "w1", slot("w1", "file:build/Dockerfile"), T0).status, 201);
  const snapshot = new ChannelBackup(db, log).export("example/test", T0 + MIN);
  assert.equal(snapshot.leases[0].hard_ms, null);
  const fresh = storage();
  const flog = new MessageLog(fresh);
  new LeaseDesk(fresh, flog, TIMES);
  const forged = { ...snapshot, leases: snapshot.leases.map((row) => ({ ...row, hard_ms: T0 + BUILD_LIMIT_MS })) };
  assert.throws(() => new ChannelBackup(fresh, flog).restore(forged, "example/test", T0 + 2 * MIN));
});

test("expiry path: heartbeats keep a forgotten slot to the limit, and not past it", () => {
  const leases = table();
  leases.take(slot("w1"), T0);
  // One heartbeat each 5 minutes: the slot stays live until the limit.
  let now = T0;
  while (now + 5 * MIN < T0 + BUILD_LIMIT_MS) {
    now += 5 * MIN;
    assert.equal(leases.heartbeat("w1", now).leases.length, 1, `live at ${(now - T0) / MIN} min`);
  }
  assert.equal(leases.list(now).leases.length, 1);
  // The last heartbeat before the limit sets the expiry no later than the limit.
  assert.ok(leases.heartbeat("w1", now).leases[0].expires_ms <= T0 + BUILD_LIMIT_MS);
  // At the limit the lease is gone; a heartbeat after it does not bring it back.
  const after = leases.heartbeat("w1", T0 + BUILD_LIMIT_MS);
  assert.deepEqual(after.leases, []);
  assert.deepEqual(
    after.expired.map((l) => l.key),
    ["file:build/box-1/1"],
  );
  assert.deepEqual(leases.list(T0 + BUILD_LIMIT_MS + MIN).leases, []);
  // The slot is free for another agent.
  assert.equal(leases.take(slot("w2"), T0 + BUILD_LIMIT_MS + MIN).status, "taken");
});

test("a renewing take of the slot also stops at the limit", () => {
  const leases = table();
  const first = leases.take(slot("w1"), T0);
  for (let at = 10 * MIN; at <= 170 * MIN; at += 10 * MIN) leases.heartbeat("w1", T0 + at);
  const late = leases.take(slot("w1"), T0 + BUILD_LIMIT_MS - 5 * MIN);
  assert.equal(late.status, "renewed");
  assert.equal(late.lease.expires_ms, first.lease.hard_ms);
});

test("restore keeps the hard limit of a build slot and takes a slot with none (a backup from before #409)", () => {
  const db = storage();
  const log = new MessageLog(db);
  const desk = new LeaseDesk(db, log, TIMES);
  assert.equal(desk.take("example/test", "w1", slot("w1"), T0).status, 201);
  const snapshot = new ChannelBackup(db, log).export("example/test", T0 + MIN);
  assert.equal(snapshot.leases[0].hard_ms, T0 + BUILD_LIMIT_MS);
  // A fresh storage for each restore.
  const restore = (shot) => {
    const fresh = storage();
    const flog = new MessageLog(fresh);
    const target = new LeaseDesk(fresh, flog, TIMES);
    new ChannelBackup(fresh, flog).restore(shot, "example/test", T0 + 2 * MIN);
    return target.list("example/test", T0 + 2 * MIN).body.leases;
  };
  assert.deepEqual(
    restore(snapshot).map((l) => [l.key, l.hard_limit]),
    [["file:build/box-1/1", new Date(T0 + BUILD_LIMIT_MS).toISOString()]],
  );
  const old = { ...snapshot, leases: snapshot.leases.map((row) => ({ ...row, hard_ms: null })) };
  assert.equal(restore(old).length, 1);
  const bad = { ...snapshot, leases: snapshot.leases.map((row) => ({ ...row, hard_ms: T0 + 2 * BUILD_LIMIT_MS })) };
  assert.throws(() => restore(bad));
});

// ---- the route

let mf;
let channels = 0;
const channel = () => `http://localhost/v1/channels/NeoTech/build-age-${++channels}`;
before(async () => {
  mf = await startBroker({
    bindings: { COOR_TEST_LEASE_TTL_MS: "400", COOR_TEST_BUILD_LIMIT_MS: "1500" },
  });
});
after(() => mf?.dispose());

const snapshot = (host) => ({
  host,
  measured_at: new Date().toISOString().replace(/\.\d+Z$/, "Z"),
  load_1m: 2,
  cores: 4,
  memory_free_mb: 4096,
  disk_free_mb: 50_000,
  builds: 0,
  build_limit: 2,
  runner: "idle",
  usage: null,
  windows: null,
  capacity: "full",
  endpoint: null,
  reply_to: null,
});
const json = { "Content-Type": "application/json" };
const call = async (base, agent, method, path, body) => {
  const res = await mf.dispatchFetch(`${base}/${path}`, {
    method,
    headers: { ...auth(agent), ...(body === undefined ? {} : json) },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
  return { status: res.status, body: await res.json() };
};

test("route: a forgotten slot ends by age although its agent sends heartbeats; the list shows age and limit", async () => {
  const base = channel();
  assert.equal((await call(base, "hostbot", "POST", "host", snapshot("box-1"))).status, 200);
  const taken = await call(base, "w1", "POST", "build", {});
  assert.equal(taken.status, 201);
  assert.equal(Date.parse(taken.body.hard_limit) - Date.parse(taken.body.taken_at), 1500);
  const listed = (await call(base, "w1", "GET", "build")).body.hosts[0].slots[0];
  assert.equal(listed.taken_at, taken.body.taken_at);
  assert.equal(listed.hard_limit, taken.body.hard_limit);
  assert.ok(Number.isInteger(listed.age_s) && listed.age_s >= 0);
  // The agent never releases and the monitor sends heartbeats. The broker ends the slot at its limit.
  const end = Date.parse(taken.body.hard_limit);
  while (Date.now() < end + 300) {
    await call(base, "w1", "POST", "heartbeat", {});
    await new Promise((resolve) => setTimeout(resolve, 150));
  }
  const ended = (await call(base, "w1", "GET", "build")).body.hosts[0];
  assert.equal(ended.used, 0);
  assert.deepEqual(ended.slots, []);
  assert.equal((await call(base, "w2", "POST", "build", {})).status, 201, "the slot is free for another agent");
});
