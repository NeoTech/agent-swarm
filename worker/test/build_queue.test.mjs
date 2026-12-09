// The waiting line and the release of build slots (NeoTech/agent-swarm#389): place in the line, first come first served, expiry of an entry, leave and release; local workerd and an in-memory SQLite database only.
import assert from "node:assert/strict";
import { test, before, after } from "node:test";
import { BuildQueue, QUEUE_TTL_MS } from "../dist/build_queue.js";
import { BASE, auth, startBroker } from "./support/broker.mjs";
import { storage } from "./support/sqlite.mjs";
import { issueToken, startTokenBroker } from "./support/tokens.mjs";

test("queue: join keeps the place on a renewal; leave says whether the agent was in the line", () => {
  const queue = new BuildQueue(storage());
  queue.join("a", null, 1000);
  queue.join("b", "box-1", 1001);
  queue.join("a", "box-2", 1002);
  assert.deepEqual(
    queue.waiting(1003).map((w) => [w.agent, w.host]),
    [
      ["a", "box-2"],
      ["b", "box-1"],
    ],
  );
  assert.equal(queue.leave("a"), true);
  assert.equal(queue.leave("a"), false);
});

test("queue: an entry that is not renewed for the time to live is dropped, a renewed one stays", () => {
  const queue = new BuildQueue(storage());
  queue.join("old", null, 0);
  queue.join("fresh", null, QUEUE_TTL_MS);
  queue.join("old2", null, 0);
  queue.join("old2", null, QUEUE_TTL_MS); // renewed
  assert.deepEqual(
    queue.waiting(QUEUE_TTL_MS + 1).map((w) => w.agent),
    ["fresh", "old2"],
  );
});

let mf;
before(async () => {
  mf = await startBroker();
});
after(async () => {
  await mf?.dispose();
});

let channels = 0;
const channel = () => `http://localhost/v1/channels/NeoTech/queue-${++channels}`;
const snapshot = (host, fields = {}) => ({
  host,
  measured_at: new Date().toISOString().replace(/\.\d+Z$/, "Z"),
  load_1m: 2,
  cores: 4,
  memory_free_mb: 4096,
  disk_free_mb: 50_000,
  builds: 0,
  build_limit: 1,
  runner: "idle",
  usage: null,
  windows: null,
  capacity: "full",
  endpoint: null,
  reply_to: null,
  ...fields,
});
const call = async (base, agent, method, body) => {
  const res = await mf.dispatchFetch(`${base}/build`, {
    method,
    headers: { ...auth(agent), ...(body === undefined ? {} : { "Content-Type": "application/json" }) },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
  return { status: res.status, body: await res.json() };
};
const setup = async (fields) => {
  const base = channel();
  const res = await mf.dispatchFetch(`${base}/host`, {
    method: "POST",
    headers: { ...auth("h-agent"), "Content-Type": "application/json" },
    body: JSON.stringify(snapshot("box-1", fields)),
  });
  assert.equal(res.status, 200);
  return base;
};
const take = (base, agent, body = { wait: true }) => call(base, agent, "POST", body);
const release = (base, agent) => call(base, agent, "DELETE");

test("wait on a full fleet: 202 with the place in the line; asking again keeps the place", async () => {
  const base = await setup();
  assert.equal((await take(base, "w1")).status, 201);
  const a = await take(base, "w2");
  assert.deepEqual([a.status, a.body.queued, a.body.position], [202, true, 1]);
  const b = await take(base, "w3");
  assert.deepEqual([b.status, b.body.position], [202, 2]);
  const again = await take(base, "w2");
  assert.deepEqual([again.status, again.body.position], [202, 1]);
  const list = await call(base, "w1", "GET");
  assert.deepEqual(list.body.waiting, [
    { position: 1, agent: "w2", host: null },
    { position: 2, agent: "w3", host: null },
  ]);
});

test("a full fleet without wait stays 409 build_full and does not join the line", async () => {
  const base = await setup();
  await take(base, "w1");
  const full = await take(base, "w2", {});
  assert.deepEqual([full.status, full.body.error.code], [409, "build_full"]);
  assert.deepEqual((await call(base, "w1", "GET")).body.waiting, []);
});

test("first come first served: a freed slot goes to the head of the line, not to a later caller or a no-wait caller", async () => {
  const base = await setup();
  await take(base, "w1");
  await take(base, "w2"); // line: w2
  await take(base, "w3"); // line: w2, w3
  assert.equal((await release(base, "w1")).status, 200);
  const late = await take(base, "w4", {});
  assert.deepEqual([late.status, late.body.error.code], [409, "build_full"]);
  const second = await take(base, "w3");
  assert.deepEqual([second.status, second.body.position], [202, 2]);
  const head = await take(base, "w2");
  assert.deepEqual([head.status, head.body.key], [201, "file:build/box-1/1"]);
  assert.deepEqual(
    (await call(base, "w2", "GET")).body.waiting.map((w) => w.agent),
    ["w3"],
  );
});

test("release frees the slot and says which; a release with nothing held is 200 with released null", async () => {
  const base = await setup();
  await take(base, "w1");
  const freed = await release(base, "w1");
  assert.deepEqual([freed.status, freed.body.released, freed.body.left_queue], [200, "file:build/box-1/1", false]);
  const none = await release(base, "w1");
  assert.deepEqual([none.status, none.body.released], [200, null]);
  assert.equal((await take(base, "w2")).status, 201);
});

test("release by a waiting agent leaves the line", async () => {
  const base = await setup();
  await take(base, "w1");
  await take(base, "w2");
  await take(base, "w3");
  const left = await release(base, "w2");
  assert.deepEqual([left.status, left.body.released, left.body.left_queue], [200, null, true]);
  const w3 = await take(base, "w3");
  assert.deepEqual([w3.status, w3.body.position], [202, 1]);
});

test("a named host in the line: an agent for a different host is served first when its host has room", async () => {
  const base = channel();
  for (const [host, agent] of [
    ["box-1", "h1"],
    ["box-2", "h2"],
  ]) {
    await mf.dispatchFetch(`${base}/host`, {
      method: "POST",
      headers: { ...auth(agent), "Content-Type": "application/json" },
      body: JSON.stringify(snapshot(host)),
    });
  }
  await take(base, "w1", { host: "box-1", wait: true });
  const queued = await take(base, "w2", { host: "box-1", wait: true });
  assert.equal(queued.status, 202);
  // box-2 is free: the agent for box-1 in the line does not hold it back.
  const other = await take(base, "w3", { host: "box-2", wait: true });
  assert.deepEqual([other.status, other.body.key], [201, "file:build/box-2/1"]);
  // an any-host agent behind the line finds box-2 full and box-1 reserved for w2
  const any = await take(base, "w4");
  assert.deepEqual([any.status, any.body.position], [202, 2]);
});

test("no snapshot at all: wait gives build_full, not a line nobody can serve", async () => {
  const answer = await take(channel(), "w1");
  assert.deepEqual([answer.status, answer.body.error.code], [409, "build_full"]);
});

test("the role of the route: an unknown caller is refused for DELETE too", async () => {
  const base = await setup();
  const res = await mf.dispatchFetch(`${base}/build`, { method: "DELETE" });
  assert.equal(res.status, 401);
});

test("a line-only leave (?scope=line) leaves the line and never frees a slot that the caller holds", async () => {
  const base = await setup();
  assert.equal((await take(base, "w1")).status, 201);
  assert.equal((await take(base, "w2")).status, 202);
  const line = (agent) => mf.dispatchFetch(`${base}/build?scope=line`, { method: "DELETE", headers: auth(agent) });
  const holderAnswer = await (await line("w1")).json();
  assert.deepEqual([holderAnswer.released, holderAnswer.left_queue], [null, false]);
  const held = (await call(base, "w1", "GET")).body.hosts[0];
  assert.deepEqual([held.used, held.slots.map((s) => s.holder)], [1, ["w1"]], "the slot of the caller stays");
  const waiter = await (await line("w2")).json();
  assert.deepEqual([waiter.released, waiter.left_queue], [null, true]);
  assert.deepEqual((await call(base, "w1", "GET")).body.waiting, []);
  const other = await mf.dispatchFetch(`${base}/build?scope=x`, { method: "DELETE", headers: auth("w1") });
  assert.equal(other.status, 400);
});

test("a take that the token limit refuses keeps the place in the line", async () => {
  const { mf: tokenMf, secret } = await startTokenBroker();
  try {
    const base = BASE; // a token is bound to this channel; the broker is new for this test
    const w = await issueToken(tokenMf, secret, "w-limited", "worker", { limits: { leases: 1 } });
    const holder = await issueToken(tokenMf, secret, "w-holder", "worker");
    const host = await issueToken(tokenMf, secret, "h-agent", "worker");
    const send = (token, method, path, body) =>
      tokenMf
        .dispatchFetch(`${base}${path}`, {
          method,
          headers: {
            Authorization: `Bearer ${token}`,
            ...(body === undefined ? {} : { "Content-Type": "application/json" }),
          },
          ...(body === undefined ? {} : { body: JSON.stringify(body) }),
        })
        .then(async (res) => ({ status: res.status, body: await res.json() }));
    assert.equal((await send(host.token, "POST", "/host", snapshot("box-1"))).status, 200);
    assert.equal((await send(holder.token, "POST", "/build", {})).status, 201);
    assert.equal((await send(w.token, "POST", "/leases", { key: "issue:5", kind: "work" })).status, 201);
    assert.equal((await send(w.token, "POST", "/build", { wait: true })).status, 202);
    assert.equal((await send(holder.token, "DELETE", "/build")).status, 200);
    const refused = await send(w.token, "POST", "/build", { wait: true });
    assert.deepEqual([refused.status, refused.body.error.code], [409, "lease_limit"]);
    const list = await send(host.token, "GET", "/build");
    assert.deepEqual(
      list.body.waiting.map((e) => e.agent),
      ["w-limited"],
      "the place stays",
    );
  } finally {
    await tokenMf.dispose();
  }
});
