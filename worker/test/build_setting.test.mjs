// The build slot setting of a host (NeoTech/agent-swarm#677): off (the default), a fixed number or load; the order of the hosts for any, also by the free builds that a host reports (#679); local workerd and an in-memory SQLite database only.
import assert from "node:assert/strict";
import { test, before, after } from "node:test";
import { BuildLimits, MAX_SLOTS, buildSetting, freeBuilds } from "../dist/build_limit.js";
import { auth, startBroker } from "./support/broker.mjs";
import { storage } from "./support/sqlite.mjs";

const NOW = Date.parse("2026-12-26T10:00:00Z");
const nobody = () => false;
const agent = (build_limit, over = {}) => ({
  agent_id: "a",
  host: "h1",
  at: new Date(NOW).toISOString(),
  stale: false,
  load_1m: 9,
  cores: 8,
  build_limit,
  free_builds: null,
  ...over,
});
const resolve = (limits, ...agents) => limits.resolve([{ host: "h1", agents }], nobody)[0];

test("setting: the newest snapshot that has one decides; no setting is off", () => {
  assert.equal(buildSetting([agent(null)]), "off");
  assert.equal(buildSetting([agent(null), agent(2), agent("load")]), 2);
  assert.equal(buildSetting([agent("off"), agent(2)]), "off");
});

test("off: the limit is the highest slot number, and the load only changes the guess", () => {
  const limits = new BuildLimits(storage());
  const first = resolve(limits, agent("off"));
  assert.deepEqual([first.mode, first.limit, first.max, first.guess], ["off", MAX_SLOTS, MAX_SLOTS, 7]);
  const next = resolve(limits, agent("off", { at: new Date(NOW + 1000).toISOString() }));
  assert.deepEqual([next.limit, next.guess], [MAX_SLOTS, 6]);
});

test("fixed: the load and a stale snapshot do not change the number, up or down", () => {
  const limits = new BuildLimits(storage());
  for (const over of [{ load_1m: 99 }, { load_1m: 0 }, { load_1m: null }, { stale: true }]) {
    const host = resolve(limits, agent(12, over));
    assert.deepEqual([host.mode, host.limit, host.max], ["fixed", 12, 12]);
  }
});

test("load: the broker steps the limit, at most the cores", () => {
  const limits = new BuildLimits(storage());
  const host = resolve(limits, agent("load"));
  assert.deepEqual([host.mode, host.limit, host.max], ["load", 7, 8]);
});

// Issue #676: a Windows host always sends `load_1m: null`.
test("no load (Windows): with load the limit stays at the cores, with off the guess does", () => {
  for (const [setting, limit] of [
    ["load", 8],
    ["off", MAX_SLOTS],
  ]) {
    const limits = new BuildLimits(storage());
    for (const seconds of [0, 60, 120]) {
      const at = new Date(NOW + seconds * 1000).toISOString();
      const host = resolve(limits, agent(setting, { load_1m: null, at }));
      assert.deepEqual([host.mode, host.limit, host.guess], [setting, limit, 8]);
    }
  }
});

test("free builds: the newest number that is not stale counts; the guess and the limit do not change", () => {
  const at = new Date(NOW - 1000).toISOString();
  assert.equal(freeBuilds([agent("off")]), null);
  assert.equal(freeBuilds([agent("off", { free_builds: 3, stale: true })]), null);
  assert.deepEqual(freeBuilds([agent(null), agent(null, { free_builds: 0, at }), agent(null, { free_builds: 5 })]), {
    builds: 0,
    at: NOW - 1000,
  });
  for (const [setting, limit] of [
    ["off", MAX_SLOTS],
    ["load", 7],
    [2, 2],
  ]) {
    const host = resolve(new BuildLimits(storage()), agent(setting, { free_builds: 0 }));
    assert.deepEqual([host.limit, host.free?.builds], [limit, 0]);
  }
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
const channel = () => `http://localhost/v1/channels/NeoTech/setting-${++channels}`;
const send = async (base, who, method, path, body) => {
  const res = await mf.dispatchFetch(`${base}/${path}`, {
    method,
    headers: { ...auth(who), ...(body === undefined ? {} : { "Content-Type": "application/json" }) },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
  return { status: res.status, body: await res.json() };
};
const report = async (base, who, host, fields = {}) => {
  const measured_at = new Date().toISOString();
  const answer = await send(base, who, "POST", "host", { host, measured_at, load_1m: 2, cores: 4, ...fields });
  assert.equal(answer.status, 200);
};
const take = (base, who, body = {}) => send(base, who, "POST", "build", body);

test("route: a host with no setting gives a slot to each agent, also above its cores and its load", async () => {
  const base = channel();
  await report(base, "h1-agent", "box-1", { load_1m: 50 });
  for (let i = 1; i <= 6; i++) {
    const answer = await take(base, `w${i}`, { host: "box-1" });
    assert.deepEqual([answer.status, answer.body.key], [201, `file:build/box-1/${i}`]);
  }
  const { hosts } = (await send(base, "w1", "GET", "build")).body;
  assert.deepEqual([hosts[0].mode, hosts[0].used, hosts[0].slots.length], ["off", 6, 6]);
  assert.equal("guess" in hosts[0], false, "the guess is not a limit: it stays in the broker");
});

test("route: any takes the host with room, not the host that has no limit and a high load", async () => {
  const base = channel();
  await report(base, "h1-agent", "busy", { load_1m: 50, cores: 2, build_limit: "off" }); // guess 1
  await report(base, "h2-agent", "quiet", { build_limit: 3 });
  assert.equal((await take(base, "w1", { any: true })).body.key, "file:build/quiet/1");
  assert.equal((await take(base, "w2", { any: true })).body.key, "file:build/quiet/2");
  // One each: the label breaks the tie. Then quiet has more room again.
  assert.equal((await take(base, "w3", { any: true })).body.key, "file:build/busy/1");
  assert.equal((await take(base, "w4", { any: true })).body.key, "file:build/quiet/3");
  // The full host gives nothing; the host with no limit always does.
  assert.equal((await take(base, "w5", { host: "quiet" })).status, 409);
  assert.equal((await take(base, "w5", { any: true })).body.key, "file:build/busy/2");
});

test("route: an agent with no setting does not end the fixed number of a different agent of the host", async () => {
  const base = channel();
  await report(base, "h1-agent", "box-1", { build_limit: 1 });
  await report(base, "h2-agent", "box-1");
  assert.equal((await take(base, "w1")).status, 201);
  assert.equal((await take(base, "w2")).body.error.code, "build_full");
});

// Issue #679: the build queue of the host says how many builds it can start.
test("route: any follows the free builds of the hosts, not the guess from the load", async () => {
  const base = channel();
  // The guess is 4 for idle and 1 for busy: without the numbers idle would be first.
  await report(base, "h1-agent", "idle", { load_1m: 0, free_builds: 0 });
  await report(base, "h2-agent", "busy", { load_1m: 50, cores: 2, free_builds: 2 });
  assert.equal((await take(base, "w1", { any: true })).body.key, "file:build/busy/1");
  assert.equal((await take(base, "w2", { any: true })).body.key, "file:build/busy/2");
  // Both have no room now: the label breaks the tie, and a host with no limit refuses nothing.
  assert.equal((await take(base, "w3", { any: true })).body.key, "file:build/busy/3");
  assert.equal((await take(base, "w4", { any: true })).body.key, "file:build/idle/1");
});

test("route: a slot from before the report does not come off the number of the host", async () => {
  const base = channel();
  for (const who of ["w1", "w2"]) {
    await report(base, "h1-agent", "box-1");
    assert.equal((await take(base, who, { host: "box-1" })).status, 201);
  }
  // The clock of the broker has whole milliseconds: the report must be later than the slots.
  await new Promise((done) => setTimeout(done, 20));
  // box-1 has room for 2 more next to its 2 slots; box-2 has a guess of 1.
  await report(base, "h1-agent", "box-1", { free_builds: 2 });
  await report(base, "h2-agent", "box-2", { cores: 1, load_1m: 0 });
  assert.equal((await take(base, "w3", { any: true })).body.key, "file:build/box-1/3");
  assert.equal((await take(base, "w4", { any: true })).body.key, "file:build/box-1/4");
  assert.equal((await take(base, "w5", { any: true })).body.key, "file:build/box-2/1");
});

test("route: the number never gives a slot above the limit of the host", async () => {
  const base = channel();
  await report(base, "h1-agent", "box-1", { build_limit: 1, free_builds: 9 });
  assert.equal((await take(base, "w1", { any: true })).status, 201);
  assert.equal((await take(base, "w2", { any: true })).body.error.code, "build_full");
});
