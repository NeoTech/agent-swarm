// Build slots across hosts (NeoTech/agent-swarm#389): the limit rule (overloaded, idle, stale snapshot, maximum reached), the slot take on the lease table and the route; local workerd and an in-memory SQLite database only.
import assert from "node:assert/strict";
import { test, before, after } from "node:test";
import { BuildLimits, minLimit, stepLimit } from "../dist/build_limit.js";
import { parseBuildBody, parseSlotKey, slotKey } from "../dist/build_rules.js";
import { HOST_STALE_MS } from "../dist/host_snapshot.js";
import { auth, release, startBroker } from "./support/broker.mjs";
import { storage } from "./support/sqlite.mjs";

// ---- the limit rule

test("limit rule: overloaded lowers by one, never below 1", () => {
  assert.equal(stepLimit(3, 4, 9, 4, false), 2);
  assert.equal(stepLimit(1, 4, 9, 4, false), 1);
});

test("limit rule: idle raises by one, never above the maximum", () => {
  assert.equal(stepLimit(2, 4, 0.5, 4, false), 3);
  assert.equal(stepLimit(4, 4, 0.5, 4, false), 4);
});

test("limit rule: a load between half and all of the threads, or an unknown load, keeps the limit", () => {
  assert.equal(stepLimit(2, 4, 2, 4, false), 2);
  assert.equal(stepLimit(2, 4, 4, 4, false), 2);
  assert.equal(stepLimit(2, 4, null, 4, false), 2);
});

test("limit rule: a lowered maximum caps the kept limit", () => {
  assert.equal(stepLimit(4, 2, 3, 4, false), 2);
});

// The hosts of the rule tests have the setting `load` (NeoTech/agent-swarm#677): the maximum is the core count.
const NOW = Date.parse("2026-12-06T10:00:00Z");
const view = (host, over = {}, at = NOW, stale = false) => ({
  agents: [
    {
      agent_id: "a",
      host,
      at: new Date(at).toISOString(),
      stale,
      load_1m: 0.1,
      cores: 3,
      build_limit: "load",
      ...over,
    },
  ],
  host,
});

const nobody = () => false;

test("a fresh snapshot steps the limit once; the same snapshot again changes nothing", () => {
  const limits = new BuildLimits(storage());
  assert.equal(limits.resolve([view("h1", { load_1m: 9 })], nobody)[0].limit, 2);
  assert.equal(limits.resolve([view("h1", { load_1m: 9 })], nobody)[0].limit, 2);
  assert.equal(limits.resolve([view("h1", { load_1m: 9 }, NOW + 1000)], nobody)[0].limit, 1);
  assert.equal(limits.resolve([view("h1", { load_1m: 9 }, NOW + 2000)], nobody)[0].limit, 1);
  assert.equal(limits.resolve([view("h1", { load_1m: 0 }, NOW + 3000)], nobody)[0].limit, 2);
});

test("a stale snapshot keeps the last limit, also when it would step", () => {
  const limits = new BuildLimits(storage());
  assert.equal(limits.resolve([view("h1", { load_1m: 9 })], nobody)[0].limit, 2);
  const kept = limits.resolve([view("h1", { load_1m: 0 }, NOW + HOST_STALE_MS + 1000, true)], nobody)[0];
  assert.deepEqual([kept.limit, kept.stale], [2, true]);
});

test("a host never seen fresh and stale starts at its maximum", () => {
  const limits = new BuildLimits(storage());
  assert.equal(limits.resolve([view("h1", {}, NOW, true)], nobody)[0].limit, 3);
});

// ---- the keys and the body

test("slot keys round trip; a key that is not a slot is not parsed", () => {
  assert.deepEqual(parseSlotKey(slotKey("h-1", 2)), { host: "h-1", n: 2 });
  for (const key of [
    "file:build/h-1/0",
    "file:build/H/1",
    "file:build/h/1/2",
    "file:src/a.rs",
    "issue:1",
    "file:build/h/01",
  ])
    assert.equal(parseSlotKey(key), null, key);
});

test("the take body: host, any or empty; an unknown field, a bad label or both are refused", () => {
  assert.deepEqual(parseBuildBody("{}").value, { host: null, wait: false });
  assert.deepEqual(parseBuildBody('{"any":true}').value, { host: null, wait: false });
  assert.deepEqual(parseBuildBody('{"host":"box-1"}').value, { host: "box-1", wait: false });
  assert.deepEqual(parseBuildBody('{"wait":true}').value, { host: null, wait: true });
  for (const bad of [
    '{"host":"Box"}',
    '{"host":1}',
    '{"any":false}',
    '{"host":"a","any":true}',
    '{"wait":1}',
    '{"wait":"yes"}',
    '{"x":1}',
    "[]",
    "nope",
  ])
    assert.equal(parseBuildBody(bad).ok, false, bad);
});

// ---- the route

let mf;
before(async () => {
  mf = await startBroker();
});
after(async () => {
  await mf?.dispose();
});

let channels = 0;
const channel = () => `http://localhost/v1/channels/NeoTech/build-${++channels}`;
const snapshot = (host, fields = {}) => ({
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
  ...fields,
});
const report = (base, agent, body) =>
  mf.dispatchFetch(`${base}/host`, {
    method: "POST",
    headers: { ...auth(agent), "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
const call = async (base, agent, method, body, path = "build") => {
  const res = await mf.dispatchFetch(`${base}/${path}`, {
    method,
    headers: { ...auth(agent), ...(body === undefined ? {} : { "Content-Type": "application/json" }) },
    ...(body === undefined ? {} : { body: typeof body === "string" ? body : JSON.stringify(body) }),
  });
  return { status: res.status, body: await res.json() };
};
const takeSlot = (base, agent, body = {}) => call(base, agent, "POST", body);

test("take with no snapshot of any host: build_full, nothing is taken", async () => {
  const base = channel();
  const answer = await takeSlot(base, "w1");
  assert.deepEqual([answer.status, answer.body.error.code, answer.body.hosts], [409, "build_full", []]);
});

test("take gives a slot of the lease table, once for each agent, and the same slot again on a repeat", async () => {
  const base = channel();
  assert.equal((await report(base, "h1-agent", snapshot("box-1"))).status, 200);
  const first = await takeSlot(base, "w1");
  assert.deepEqual(
    [first.status, first.body.key, first.body.kind, first.body.holder],
    [201, "file:build/box-1/1", "file", "w1"],
  );
  const again = await takeSlot(base, "w1");
  assert.deepEqual(
    [again.status, again.body.key, again.body.lease_id],
    [200, "file:build/box-1/1", first.body.lease_id],
  );
  const second = await takeSlot(base, "w2");
  assert.deepEqual([second.status, second.body.key], [201, "file:build/box-1/2"]);
});

test("max reached: the take after the limit is refused with the limits, and a release frees the slot", async () => {
  const base = channel();
  await report(base, "h1-agent", snapshot("box-1")); // limit 2: load 2 of 4 threads keeps it
  await takeSlot(base, "w1");
  await takeSlot(base, "w2");
  const full = await takeSlot(base, "w3");
  assert.deepEqual(
    [full.status, full.body.error.code, full.body.hosts],
    [409, "build_full", [{ host: "box-1", limit: 2, used: 2 }]],
  );
  assert.equal((await release(mf, "w1", "file:build/box-1/1", { base })).status, 200);
  const freed = await takeSlot(base, "w3");
  assert.deepEqual([freed.status, freed.body.key], [201, "file:build/box-1/1"]);
});

test("overloaded host: the first snapshot lowers its limit by one; an idle host keeps its maximum", async () => {
  const base = channel();
  await report(base, "h1-agent", snapshot("busy", { load_1m: 9, cores: 2, build_limit: "load" })); // 2 -> 1
  await report(base, "h2-agent", snapshot("idle", { load_1m: 0.1, cores: 2, build_limit: "load" })); // 2 (maximum)
  const list = await call(base, "w1", "GET", undefined);
  assert.deepEqual(
    list.body.hosts.map((h) => [h.host, h.limit, h.max, h.used]),
    [
      ["busy", 1, 2, 0],
      ["idle", 2, 2, 0],
    ],
  );
});

test("any host: the host with most free slots is first; --host takes only that host", async () => {
  const base = channel();
  await report(base, "h1-agent", snapshot("busy", { load_1m: 9, cores: 2, build_limit: "load" })); // 2 -> 1
  await report(base, "h2-agent", snapshot("idle", { load_1m: 0.1 })); // fixed at 2
  const first = await takeSlot(base, "w1", { any: true });
  assert.equal(first.body.key, "file:build/idle/1");
  const named = await takeSlot(base, "w2", { host: "busy" });
  assert.equal(named.body.key, "file:build/busy/1");
  const full = await takeSlot(base, "w3", { host: "busy" });
  assert.equal(full.body.error.code, "build_full");
  const other = await takeSlot(base, "w3");
  assert.equal(other.body.key, "file:build/idle/2");
  const elsewhere = await takeSlot(base, "w1", { host: "busy" });
  assert.deepEqual([elsewhere.status, elsewhere.body.error.code], [409, "build_held"]);
});

test("an unknown host is 404; a bad body is 400; a snapshot of another host does not count", async () => {
  const base = channel();
  await report(base, "h1-agent", snapshot("box-1"));
  assert.equal((await takeSlot(base, "w1", { host: "nowhere" })).status, 404);
  assert.equal((await takeSlot(base, "w1", { host: "Bad Host" })).status, 400);
  assert.equal((await takeSlot(base, "w1", "not json")).status, 400);
  assert.equal((await call(base, "w1", "PUT", undefined)).status, 405);
});

test("race: eight agents ask at once for two slots; exactly two get one and no slot has two holders", async () => {
  const base = channel();
  await report(base, "h1-agent", snapshot("box-1"));
  const answers = await Promise.all(Array.from({ length: 8 }, (_, i) => takeSlot(base, `w${i}`)));
  const won = answers.filter((a) => a.status === 201);
  assert.equal(won.length, 2);
  assert.deepEqual(won.map((a) => a.body.key).sort(), ["file:build/box-1/1", "file:build/box-1/2"]);
  assert.ok(
    answers.filter((a) => a.status !== 201).every((a) => a.status === 409 && a.body.error.code === "build_full"),
  );
  const list = await call(base, "w0", "GET", undefined);
  assert.deepEqual(
    list.body.hosts[0].slots.map((s) => s.n),
    [1, 2],
  );
});

test("a slot lease expires with its heartbeat like any lease: it is in the lease list", async () => {
  const base = channel();
  await report(base, "h1-agent", snapshot("box-1"));
  await takeSlot(base, "w1");
  const leases = await (await mf.dispatchFetch(`${base}/leases`, { headers: auth("w1") })).json();
  assert.deepEqual(
    leases.leases.map((l) => [l.key, l.holder]),
    [["file:build/box-1/1", "w1"]],
  );
});

// ---- fix round of PR 392

test("limit steps once for each call, not for each snapshot: snapshots between two calls count once", () => {
  const limits = new BuildLimits(storage());
  assert.equal(limits.resolve([view("h1", { load_1m: 9, cores: 8 })], nobody)[0].limit, 7);
  // one newer overloaded snapshot, one call: one step (the route test below has several snapshots)
  assert.equal(limits.resolve([view("h1", { load_1m: 9, cores: 8 }, NOW + 3000)], nobody)[0].limit, 6);
  // two monitors on one host: the newest one counts once
  const two = view("h1", { load_1m: 9, cores: 8 }, NOW + 5000);
  two.agents.push({ ...two.agents[0], agent_id: "b", at: new Date(NOW + 4000).toISOString() });
  assert.equal(limits.resolve([two], nobody)[0].limit, 5);
});

test("route: four overloaded reports and one list step the limit once; a list again changes nothing", async () => {
  const base = channel();
  for (let i = 0; i < 4; i++) {
    await report(base, "h1-agent", snapshot("busy", { load_1m: 9, cores: 8, build_limit: "load" }));
    await new Promise((r) => setTimeout(r, 1100)); // measured_at has a resolution of one second
  }
  const first = await call(base, "w1", "GET", undefined);
  assert.equal(first.body.hosts[0].limit, 7);
  const again = await call(base, "w1", "GET", undefined);
  assert.equal(again.body.hosts[0].limit, 7);
});

test("maximum: never above 999, the highest slot number", () => {
  const max = (over) => new BuildLimits(storage()).resolve([view("h1", over)], nobody)[0].max;
  assert.equal(max({ build_limit: 1001, cores: 8 }), 999);
  assert.equal(max({ build_limit: "load", cores: 65536 }), 999);
});

test("a build_limit above 999 never gives a slot that the key parser cannot read", async () => {
  const base = channel();
  await report(base, "h1-agent", snapshot("big", { build_limit: 1001, load_1m: 2 }));
  const list = await call(base, "w0", "GET", undefined);
  assert.deepEqual([list.body.hosts[0].limit, list.body.hosts[0].max], [999, 999]);
  for (let i = 0; i < 999; i++) assert.equal((await takeSlot(base, "a" + i)).status, 201);
  const over = await takeSlot(base, "late");
  assert.deepEqual([over.status, over.body.error.code], [409, "build_full"]);
  const after = await call(base, "w0", "GET", undefined);
  assert.equal(after.body.hosts[0].used, 999);
});

test("a slot is not taken with POST /leases (#657)", async () => {
  const base = channel();
  await report(base, "h1-agent", snapshot("box-1"));
  const hand = await mf.dispatchFetch(`${base}/leases`, {
    method: "POST",
    headers: { ...auth("hand"), "Content-Type": "application/json" },
    body: JSON.stringify({ key: "file:build/box-1/1", kind: "file", modules: [] }),
  });
  assert.equal(hand.status, 400);
  const w1 = await takeSlot(base, "w1");
  assert.deepEqual([w1.status, w1.body.key], [201, "file:build/box-1/1"]);
  assert.equal((await takeSlot(base, "w2")).status, 201);
  const w3 = await takeSlot(base, "w3");
  assert.deepEqual(
    [w3.status, w3.body.error.code, w3.body.hosts],
    [409, "build_full", [{ host: "box-1", limit: 2, used: 2 }]],
  );
});

// ---- the limit of a busy host comes back (NeoTech/agent-swarm#668)

test("limit rule: with an agent in the line, a load below 0.8 of the threads raises by one; without one it does not", () => {
  assert.equal(stepLimit(3, 24, 15.5, 24, true), 4);
  assert.equal(stepLimit(3, 24, 15.5, 24, false), 3);
  assert.equal(stepLimit(3, 24, 19, 24, true), 4);
  assert.equal(stepLimit(3, 24, 19.5, 24, true), 3); // 0.8 of 24 is 19.2
  assert.equal(stepLimit(3, 3, 1, 24, true), 3); // never above the maximum
  assert.equal(stepLimit(4, 24, 25, 24, true), 3); // an overloaded host goes down, also with a line
});

test("lowest limit: one slot for each 8 threads, at least 1, never above the maximum, for each load", () => {
  assert.deepEqual(
    [1, 4, 8, 15, 16, 24].map((cores) => minLimit(999, cores)),
    [1, 1, 1, 1, 2, 3],
  );
  assert.equal(minLimit(2, 24), 2);
  assert.equal(stepLimit(3, 17, 99, 24, false), 3);
  assert.equal(stepLimit(1, 17, null, 24, false), 3);
});

test("a limit that an older broker stored below the lowest limit is lifted, also with a stale snapshot", () => {
  const db = storage();
  const limits = new BuildLimits(db);
  const big = { load_1m: 20, cores: 24 };
  limits.resolve([view("h1", big)], nobody);
  db.sql.exec("UPDATE build_limits SET slots = 1");
  assert.equal(limits.resolve([view("h1", big, NOW, true)], nobody)[0].limit, 3);
});

test("the measured case: a host at its lowest limit with a line gets a slot for each fresh snapshot", () => {
  const db = storage();
  const limits = new BuildLimits(db);
  const at = (load_1m, seconds, waited) => {
    const group = view("h1", { load_1m, cores: 24 }, NOW + seconds * 1000);
    return limits.resolve([group], () => waited)[0].limit;
  };
  at(20, -60, false);
  db.sql.exec("UPDATE build_limits SET slots = 5");
  assert.deepEqual([at(30, 0, true), at(30, 60, true), at(30, 120, true)], [4, 3, 3]);
  assert.deepEqual([at(15.5, 180, false), at(15.5, 240, true), at(15.5, 300, true)], [3, 4, 5]);
});

// The broker keeps one snapshot for each agent and reads the newest: a second report needs a later broker time.
const later = () => new Promise((r) => setTimeout(r, 1100));

for (const [name, wish, raised] of [
  ["an agent that waits for any host", {}, 2],
  ["an agent that waits for this host", { host: "box-1" }, 2],
  ["an agent that waits for a different host", { host: "box-2" }, 1],
]) {
  test(`route: ${name}: the limit of box-1 at 0.6 of its threads becomes ${raised}`, async () => {
    const base = channel();
    const busy = { load_1m: 9, cores: 2, build_limit: "load" };
    await report(base, "h1-agent", snapshot("box-1", busy)); // 2 -> 1
    await report(base, "h2-agent", snapshot("box-2", busy)); // 2 -> 1
    assert.equal((await takeSlot(base, "w1", { host: "box-1" })).status, 201);
    assert.equal((await takeSlot(base, "w2", { host: "box-2" })).status, 201);
    assert.equal((await takeSlot(base, "w3", { ...wish, wait: true })).status, 202);
    await later();
    await report(base, "h1-agent", snapshot("box-1", { ...busy, load_1m: 1.2 }));
    const list = await call(base, "w1", "GET", undefined);
    assert.equal(list.body.hosts.find((h) => h.host === "box-1").limit, raised);
    const asked = await takeSlot(base, "w3", { ...wish, wait: true });
    assert.deepEqual([asked.status, asked.body.key], raised === 2 ? [201, "file:build/box-1/2"] : [202, undefined]);
  });
}
