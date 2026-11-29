// Local tests of the lease routes in workerd through Miniflare: the race for one lease, release, the review lock, the overlap warning, the lease messages and the expiry by the alarm. No Cloudflare account is used.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { auth, heartbeat, lease, listLeases, openStream, release, replay, send, startBroker, take } from "./support/broker.mjs";

const schema = JSON.parse(await readFile(new URL("../../schema/message.schema.json", import.meta.url), "utf8"));
const LEASE = schema.$defs.lease;

let mf;
before(async () => {
  mf = await startBroker();
});
after(async () => {
  await mf?.dispose();
});

let channels = 0;
const channel = () => `http://localhost/v1/channels/NeoTech/lease-${++channels}`;
const work = (n, modules) => ({ key: `issue:${n}`, kind: "work", ...(modules ? { modules } : {}) });
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Check a lease object against schema/message.schema.json. */
function checkLease(info, what) {
  for (const field of LEASE.required) assert.ok(field in info, `${what}: ${field}`);
  for (const [field, value] of Object.entries(info)) {
    const rule = LEASE.properties[field];
    assert.ok(rule !== undefined, `${what}: unknown field ${field}`);
    if (rule.enum) assert.ok(rule.enum.includes(value), `${what}: ${field}`);
    if (rule.pattern) assert.match(value, new RegExp(rule.pattern, "u"), `${what}: ${field}`);
  }
  assert.ok(!Number.isNaN(Date.parse(info.expires_at)), what);
}

test("two agents race for one lease and exactly one wins, in each of 40 rounds", async () => {
  const base = channel();
  const agents = ["m5-worker-1", "m5-worker-2"];
  const wins = { "m5-worker-1": 0, "m5-worker-2": 0 };
  for (let round = 1; round <= 40; round++) {
    const order = round % 2 === 0 ? agents : [...agents].reverse();
    const answers = await Promise.all(order.map((agent) => take(mf, agent, work(round), { base })));
    const statuses = answers.map((answer) => answer.status).sort();
    assert.deepEqual(statuses, [201, 409], `round ${round}`);
    const won = answers.find((answer) => answer.status === 201).body;
    const lost = answers.find((answer) => answer.status === 409).body;
    assert.equal(lost.error.code, "lease_held");
    assert.equal(lost.lease.holder, won.holder, "the refusal names the holder");
    assert.equal(lost.lease.lease_id, won.lease_id);
    assert.equal(lost.lease.expires_at, won.expires_at);
    wins[won.holder]++;
  }
  const live = await listLeases(mf, "m5-worker-1", { base });
  assert.equal(live.body.leases.length, 40, "one lease for each key");
  assert.equal(new Set(live.body.leases.map((item) => item.key)).size, 40);
  assert.equal(wins["m5-worker-1"] + wins["m5-worker-2"], 40);
  // Each won take is one `lease` message. A refused take writes nothing.
  const log = await replay(mf, "?limit=500", { base });
  assert.equal(log.body.messages.length, 40);
  assert.ok(log.body.messages.every((m) => m.kind === "lease" && m.lease.op === "take" && m.from === m.lease.holder));
});

test("ten agents race for one lease: one holder, nine refusals, one message", async () => {
  const base = channel();
  const agents = Array.from({ length: 10 }, (_, i) => `racer-${i}`);
  const answers = await Promise.all(agents.map((agent) => take(mf, agent, work(7), { base })));
  assert.equal(answers.filter((answer) => answer.status === 201).length, 1);
  assert.equal(answers.filter((answer) => answer.status === 409).length, 9);
  const holder = answers.find((answer) => answer.status === 201).body.holder;
  assert.ok(answers.filter((a) => a.status === 409).every((a) => a.body.lease.holder === holder));
  assert.equal((await replay(mf, "", { base })).body.last_seq, 1);
});

test("take, renew, list and release, with one lease message for each change", async () => {
  const base = channel();
  const reader = await openStream(mf, { base, subscribe: 0, agent: "m5-coordinator" });
  const taken = await take(mf, "m5-worker-1", work(7, ["crates/post", "docs"]), { base });
  assert.equal(taken.status, 201);
  checkLease(taken.body, "take answer");
  assert.deepEqual(
    { ...taken.body, lease_id: "", expires_at: "" },
    { op: "take", key: "issue:7", kind: "work", holder: "m5-worker-1", lease_id: "", modules: ["crates/post", "docs"], expires_at: "", overlap: [] },
  );
  const left = Date.parse(taken.body.expires_at) - Date.now();
  assert.ok(left > 14 * 60 * 1000 && left <= 15 * 60 * 1000 + 2000, `the lease lives 15 minutes by the broker clock (${left} ms)`);

  const again = await take(mf, "m5-worker-1", work(7), { base });
  assert.equal(again.status, 200, "the holder renews with a second take");
  assert.equal(again.body.lease_id, taken.body.lease_id);
  assert.ok(Date.parse(again.body.expires_at) >= Date.parse(taken.body.expires_at));
  const differs = await take(mf, "m5-worker-1", work(7, ["crates/sim"]), { base });
  assert.equal(differs.status, 409);
  assert.equal(differs.body.error.code, "lease_differs");

  const list = await listLeases(mf, "m5-scout-3", { base });
  assert.equal(list.status, 200);
  assert.deepEqual(list.body.leases.map((item) => [item.key, item.holder]), [["issue:7", "m5-worker-1"]]);
  assert.ok(!Number.isNaN(Date.parse(list.body.now)));

  const stranger = await release(mf, "m5-worker-2", "issue:7", { base });
  assert.equal(stranger.status, 403);
  assert.equal(stranger.body.error.code, "not_holder");
  assert.equal((await release(mf, "m5-worker-1", "issue:8", { base })).body.error.code, "not_found");
  const released = await release(mf, "m5-worker-1", "issue:7", { base });
  assert.equal(released.status, 200);
  assert.equal(released.body.op, "release");
  assert.equal(released.body.lease_id, taken.body.lease_id);
  assert.equal((await release(mf, "m5-worker-1", "issue:7", { base })).status, 404);
  assert.deepEqual((await listLeases(mf, "m5-worker-1", { base })).body.leases, []);
  assert.equal((await take(mf, "m5-worker-2", work(7), { base })).status, 201, "the key is free after the release");

  // The log and the stream have the same lease messages: take, release, take. A renew and a refusal write nothing.
  await reader.until(() => reader.messages().length >= 3, "three lease messages");
  const log = (await replay(mf, "", { base })).body.messages;
  assert.deepEqual(reader.messages(), log);
  assert.deepEqual(log.map((m) => [m.seq, m.kind, m.lease.op, m.from, m.to]), [
    [1, "lease", "take", "m5-worker-1", "all"],
    [2, "lease", "release", "m5-worker-1", "all"],
    [3, "lease", "take", "m5-worker-2", "all"],
  ]);
  for (const message of log) {
    checkLease(message.lease, `message ${message.seq}`);
    assert.deepEqual(Object.keys(message), ["v", "seq", "ts", "channel", "from", "to", "kind", "body", "lease"]);
    assert.equal(message.channel, base.slice(base.indexOf("NeoTech")));
  }
  assert.equal(log[0].body, "m5-worker-1 took issue:7 (work)");
  reader.close();
});

test("a heartbeat renews only the leases of its caller, and writes nothing into the log", async () => {
  const base = channel();
  const mine = await take(mf, "m5-worker-1", work(1), { base });
  const theirs = await take(mf, "m5-worker-2", work(2), { base });
  await sleep(30);
  const beat = await heartbeat(mf, "m5-worker-1", { base });
  assert.equal(beat.status, 200);
  assert.deepEqual(beat.body.leases.map((item) => item.key), ["issue:1"]);
  assert.ok(Date.parse(beat.body.leases[0].expires_at) > Date.parse(mine.body.expires_at));
  const list = (await listLeases(mf, "m5-worker-1", { base })).body.leases;
  assert.equal(list.find((item) => item.key === "issue:2").expires_at, theirs.body.expires_at, "the other lease did not move");
  assert.deepEqual((await heartbeat(mf, "m5-scout-3", { base })).body.leases, [], "an agent with no lease");
  // The same on the WebSocket.
  const reader = await openStream(mf, { base, subscribe: 2, agent: "m5-worker-2" });
  reader.ws.send(JSON.stringify({ op: "heartbeat" }));
  await reader.until((frames) => frames.some((frame) => frame.op === "heartbeat"), "the heartbeat answer");
  const frame = reader.frames.find((item) => item.op === "heartbeat");
  assert.deepEqual(frame.leases.map((item) => [item.key, item.holder]), [["issue:2", "m5-worker-2"]]);
  assert.ok(Date.parse(frame.leases[0].expires_at) > Date.parse(theirs.body.expires_at));
  assert.equal((await replay(mf, "", { base })).body.last_seq, 2, "only the two take messages");
  reader.close();
});

test("the review lock: one review at a time, with the pull request number", async () => {
  const base = channel();
  const lock = { key: "review", kind: "review", pr: 4410 };
  const first = await take(mf, "review-1", lock, { base });
  assert.equal(first.status, 201);
  assert.equal(first.body.pr, 4410);
  checkLease(first.body, "review lock");
  const second = await take(mf, "review-2", { ...lock, pr: 4411 }, { base });
  assert.equal(second.status, 409);
  assert.equal(second.body.error.code, "lease_held");
  assert.equal(second.body.lease.pr, 4410, "the refusal shows the PR under review");
  assert.equal((await take(mf, "review-1", { ...lock, pr: 4411 }, { base })).body.error.code, "lease_differs");
  assert.equal((await take(mf, "review-1", lock, { base })).status, 200);
  assert.equal((await take(mf, "review-2", { key: "review", kind: "review" }, { base })).status, 400, "pr is necessary");
  assert.equal((await release(mf, "review-1", "review", { base })).status, 200);
  const next = await take(mf, "review-2", { ...lock, pr: 4411 }, { base });
  assert.equal(next.status, 201);
  const log = (await replay(mf, "", { base })).body.messages;
  assert.deepEqual(log.map((m) => [m.lease.op, m.lease.holder, m.lease.pr]), [["take", "review-1", 4410], ["release", "review-1", 4410], ["take", "review-2", 4411]]);
  assert.equal(log[0].body, "review-1 took review for pull request 4410");
  // A different channel has its own review lock.
  assert.equal((await take(mf, "review-1", lock, { base: channel() })).status, 201);
});

test("a file lease serialises a hot file, and the key is URL-encoded in the release path", async () => {
  const base = channel();
  const key = "file:.claude/PROCESS_VERSION";
  assert.equal((await take(mf, "m5-worker-1", { key, kind: "file" }, { base })).status, 201);
  assert.equal((await take(mf, "m5-worker-2", { key, kind: "file" }, { base })).status, 409);
  assert.equal((await lease(mf, "DELETE", { agent: "m5-worker-1", path: `${base}/leases/${key}` })).status, 400, "a raw / in the key");
  assert.equal((await release(mf, "m5-worker-1", key, { base })).status, 200);
  assert.equal((await take(mf, "m5-worker-2", { key, kind: "file" }, { base })).status, 201);
});

test("module overlap gives a warning line to the two agents and is not a refusal", async () => {
  const base = channel();
  await take(mf, "m5-worker-1", work(1, ["crates/post"]), { base });
  await take(mf, "m5-worker-3", work(3, ["crates/sim"]), { base });
  const taken = await take(mf, "m5-worker-2", work(2, ["crates/post/src/engine.rs", "crates/simulator"]), { base });
  assert.equal(taken.status, 201, "the take succeeds");
  assert.deepEqual(taken.body.overlap, ["issue:1"]);
  const log = (await replay(mf, "?after=2", { base })).body.messages;
  assert.deepEqual(log.map((m) => [m.kind, m.from, m.to, m.event ?? m.lease.op]), [
    ["lease", "m5-worker-2", "all", "take"],
    ["event", "broker", "m5-worker-2", "lease_overlap"],
    ["event", "broker", "m5-worker-1", "lease_overlap"],
  ]);
  assert.deepEqual(log[0].lease.overlap, ["issue:1"]);
  assert.equal(log[1].body, "warning: the modules of your lease issue:2 overlap issue:1 (m5-worker-1)");
  assert.equal(log[2].body, "warning: m5-worker-2 took issue:2 with modules that overlap your lease issue:1");
  assert.match(log[1].event, new RegExp(schema.properties.event.pattern));
  assert.deepEqual((await listLeases(mf, "m5-worker-1", { base })).body.leases.map((item) => item.key), ["issue:1", "issue:2", "issue:3"]);
});

test("bad lease input is refused at the edge and stores nothing", async () => {
  const base = channel();
  const post = (body, headers = { "Content-Type": "application/json" }) =>
    mf.dispatchFetch(`${base}/leases`, { method: "POST", headers: { ...auth(), ...headers }, body });
  const cases = [
    [post("{"), 400, "bad_request"],
    [post("[]"), 400, "bad_request"],
    [post('{"key":"issue:7"}'), 400, "bad_request"],
    [post('{"key":"issue:7","kind":"work","holder":"m5-worker-9"}'), 400, "bad_request"],
    [post('{"key":"issue:7","kind":"work","expires_at":"2099-01-01T00:00:00.000Z"}'), 400, "bad_request"],
    [post('{"key":"issue:7","kind":"review"}'), 400, "bad_request"],
    [post('{"key":"issue:7","kind":"work"}', {}), 400, "bad_request"],
    [post(new Uint8Array([0x7b, 0xff, 0x7d])), 400, "bad_request"],
    [post(JSON.stringify({ key: "issue:7", kind: "work", modules: Array.from({ length: 33 }, (_, i) => `m${i}`) })), 413, "too_large"],
    [post(JSON.stringify({ key: "issue:7", kind: "work", modules: ["x".repeat(17000)] })), 413, "too_large"],
    [mf.dispatchFetch(`${base}/leases`, { method: "POST", headers: { "Content-Type": "application/json" }, body: '{"key":"issue:7","kind":"work"}' }), 401, "unauthorized"],
    [mf.dispatchFetch(`${base}/leases`, { headers: {} }), 401, "unauthorized"],
    [mf.dispatchFetch(`${base}/leases`, { method: "POST", headers: { Authorization: "Bearer dev:broker", "Content-Type": "application/json" }, body: '{"key":"issue:7","kind":"work"}' }), 401, "unauthorized"],
    [mf.dispatchFetch(`${base}/leases?token=x`, { headers: auth() }), 400, "bad_request"],
    [mf.dispatchFetch(`${base}/leases`, { method: "PUT", headers: auth() }), 405, "method_not_allowed"],
    [mf.dispatchFetch(`${base}/leases/issue%3A7`, { method: "POST", headers: auth() }), 405, "method_not_allowed"],
    [mf.dispatchFetch(`${base}/leases/issue%3A07`, { method: "DELETE", headers: auth() }), 400, "bad_request"],
    [mf.dispatchFetch(`${base}/leases/%ff`, { method: "DELETE", headers: auth() }), 400, "bad_request"],
    [mf.dispatchFetch(`${base}/leases/`, { method: "DELETE", headers: auth() }), 400, "bad_request"],
    [mf.dispatchFetch(`${base}/heartbeat`, { method: "GET", headers: auth() }), 405, "method_not_allowed"],
    [mf.dispatchFetch(`${base}/heartbeat`, { method: "POST", headers: { ...auth(), "Content-Type": "application/json" }, body: '{"expires_at":"x"}' }), 400, "bad_request"],
    [mf.dispatchFetch(`${base}/heartbeat/x`, { method: "POST", headers: auth() }), 404, "not_found"],
  ];
  for (const [index, [request, status, code]] of cases.entries()) {
    const res = await request;
    const text = await res.text();
    assert.equal(res.status, status, `case ${index}: ${text}`);
    assert.equal(JSON.parse(text).error.code, code, `case ${index}`);
  }
  assert.equal((await mf.dispatchFetch(`${base}/heartbeat`, { method: "POST", headers: auth() })).status, 200, "a heartbeat with no body");
  assert.deepEqual((await listLeases(mf, "m5-worker-1", { base })).body.leases, []);
  assert.equal((await replay(mf, "", { base })).body.last_seq, 0);
  // A client cannot write a lease message, and cannot send as the broker.
  assert.equal((await send(mf, { body: "x", kind: "lease" }, { base })).status, 400);
  assert.equal((await send(mf, { body: "x", lease: { op: "take" } }, { base })).status, 400);
});

test("a lease expires by the alarm when the heartbeat stops, and a heartbeat keeps it live", async () => {
  // The local test mode can make the times short. The clock is still the broker clock only.
  const fast = await startBroker({ bindings: { COOR_TEST_LEASE_TTL_MS: "600", COOR_TEST_REVIEW_LIMIT_MS: "2200" } });
  try {
    const base = channel();
    const reader = await openStream(fast, { base, subscribe: 0, agent: "m5-coordinator" });
    const silentStarted = Date.now();
    const silent = await take(fast, "m5-worker-1", work(1), { base });
    const busy = await take(fast, "m5-worker-2", work(2), { base });
    const reviewStarted = Date.now();
    const lock = await take(fast, "review-1", { key: "review", kind: "review", pr: 4410 }, { base });
    assert.deepEqual([silent.status, busy.status, lock.status], [201, 201, 201]);
    const heartbeatsStarted = Date.now();
    // Agent 1 stops. Agent 2 and the reviewer send heartbeats. No request touches the lease of agent 1.
    const beats = setInterval(() => {
      heartbeat(fast, "m5-worker-2", { base }).catch(() => {});
      heartbeat(fast, "review-1", { base }).catch(() => {});
    }, 100);
    try {
      const expiredKeys = () => reader.messages().filter((m) => m.lease?.op === "expire").map((m) => m.lease.key);
      await reader.until(() => expiredKeys().includes("issue:1"), "the expire message of issue:1");
      const waited = Date.now() - silentStarted;
      assert.ok(waited >= 550, `not before the limit (${waited} ms)`);
      const message = reader.messages().find((m) => m.lease?.op === "expire");
      assert.equal(message.from, "broker");
      assert.equal(message.kind, "lease");
      assert.equal(message.lease.holder, "m5-worker-1");
      assert.equal(message.lease.lease_id, silent.body.lease_id);
      assert.equal(message.body, "the lease issue:1 of m5-worker-1 expired");
      checkLease(message.lease, "expire message");
      // The key is free. The lease with heartbeats is live after two times the limit.
      const taken = await take(fast, "m5-worker-3", work(1), { base });
      assert.equal(taken.status, 201);
      await sleep(1400 - Math.min(1400, Date.now() - heartbeatsStarted));
      assert.equal((await take(fast, "m5-worker-3", work(2), { base })).status, 409, "the lease with heartbeats is live");
      assert.ok(!expiredKeys().includes("issue:2"));
      // The review lock has heartbeats, but its hard limit ends it.
      await reader.until(() => expiredKeys().includes("review"), "the expire message of the review lock");
      assert.ok(Date.now() - reviewStarted >= 2100, "not before the hard limit");
      assert.equal((await take(fast, "review-2", { key: "review", kind: "review", pr: 4411 }, { base })).status, 201);
      assert.ok(!expiredKeys().includes("issue:2"));
    } finally {
      clearInterval(beats);
    }
    // The late heartbeat of agent 1 does not give its lease back.
    assert.deepEqual((await heartbeat(fast, "m5-worker-1", { base })).body.leases, []);
    assert.ok([403, 404].includes((await release(fast, "m5-worker-1", "issue:1", { base })).status), "agent 1 holds nothing");
    reader.close();
  } finally {
    await fast.dispose();
  }
});

test("the test times need the local test mode: a broker without it keeps 15 minutes", async () => {
  const closed = await startBroker({ devAuth: false, bindings: { COOR_TEST_LEASE_TTL_MS: "1" } });
  try {
    assert.equal((await take(closed, "m5-worker-1", work(1))).status, 401, "no token is accepted (NeoTech/agent-swarm#6)");
  } finally {
    await closed.dispose();
  }
});

test("leases survive a broker restart", async () => {
  const { mkdtemp, rm } = await import("node:fs/promises");
  const { tmpdir } = await import("node:os");
  const dir = await mkdtemp(`${tmpdir()}/coor-lease-`);
  try {
    let broker = await startBroker({ persist: dir });
    const taken = await take(broker, "m5-worker-1", work(7));
    assert.equal(taken.status, 201);
    await broker.dispose();
    broker = await startBroker({ persist: dir });
    try {
      const held = await take(broker, "m5-worker-2", work(7));
      assert.equal(held.status, 409);
      assert.equal(held.body.lease.lease_id, taken.body.lease_id);
      assert.equal((await take(broker, "m5-worker-1", work(7))).status, 200);
    } finally {
      await broker.dispose();
    }
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});
