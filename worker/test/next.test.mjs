// Local tests of the dispatcher route `POST .../next` in workerd through Miniflare: the pick order of the request, the race of agents for the next issue, lane limits, the retry key and the `lease` message. No Cloudflare account is used.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { auth, listLeases, next, release, replay, startBroker, take } from "./support/broker.mjs";

let mf;
before(async () => {
  mf = await startBroker();
});
after(async () => {
  await mf?.dispose();
});

let channels = 0;
const channel = () => `http://localhost/v1/channels/NeoTech/next-${++channels}`;
const c = (issue, lane = "bug") => ({ issue, lane });

test("next gives the first free candidate as a work lease and writes one take message", async () => {
  const base = channel();
  const list = [c(1422), c(9, "enhancement"), c(7)];
  const first = await next(mf, "m5-worker-1", { candidates: list, limits: { bug: 2, enhancement: 2 } }, { base });
  assert.equal(first.status, 201);
  assert.deepEqual(
    { ...first.body, lease_id: "x", expires_at: "x", taken_at: "x" },
    {
      op: "take",
      key: "issue:1422",
      kind: "work",
      holder: "m5-worker-1",
      lease_id: "x",
      modules: [],
      expires_at: "x",
      taken_at: "x",
      hard_limit: null,
      overlap: [],
      lane: "bug",
    },
  );
  assert.equal(new Date(first.body.taken_at).toISOString(), first.body.taken_at);
  assert.equal(Date.parse(first.body.expires_at) - Date.parse(first.body.taken_at), 15 * 60_000);
  const second = await next(mf, "m5-worker-2", { candidates: list }, { base });
  assert.deepEqual([second.status, second.body.key, second.body.lane], [201, "issue:9", "enhancement"]);
  const live = await listLeases(mf, "m5-worker-1", { base });
  assert.deepEqual(
    live.body.leases.map((lease) => [lease.key, lease.holder, lease.lane]),
    [
      ["issue:1422", "m5-worker-1", "bug"],
      ["issue:9", "m5-worker-2", "enhancement"],
    ],
  );
  const log = await replay(mf, "", { base });
  assert.equal(log.body.messages.length, 2);
  const message = log.body.messages[0];
  assert.deepEqual(
    [message.kind, message.from, message.to, message.lease.op, message.lease.key, message.lease.lane],
    ["lease", "m5-worker-1", "all", "take", "issue:1422", "bug"],
  );
  assert.equal(message.lease.lease_id, first.body.lease_id);
  // The holder renews and releases the lease as each other lease.
  const renew = await take(mf, "m5-worker-1", { key: "issue:1422", kind: "work" }, { base });
  assert.deepEqual([renew.status, renew.body.lease_id, renew.body.lane], [200, first.body.lease_id, "bug"]);
  assert.equal((await release(mf, "m5-worker-2", "issue:1422", { base })).status, 403);
  assert.equal((await release(mf, "m5-worker-1", "issue:1422", { base })).status, 200);
});

test("eight agents ask at the same time, in each of 10 rounds: no two get the same issue", async () => {
  const base = channel();
  const agents = Array.from({ length: 8 }, (_, i) => `m5-worker-${i + 1}`);
  const given = [];
  for (let round = 0; round < 10; round++) {
    // Five issues for eight agents: five get one issue each, and three get no issue.
    const list = Array.from({ length: 5 }, (_, i) => c(round * 5 + i + 1));
    const answers = await Promise.all(agents.map((agent) => next(mf, agent, { candidates: list }, { base })));
    const won = answers.filter((answer) => answer.status === 201);
    const lost = answers.filter((answer) => answer.status === 409);
    assert.equal(won.length, 5, `round ${round}`);
    assert.equal(lost.length, 3, `round ${round}`);
    const keys = won.map((answer) => answer.body.key);
    assert.equal(new Set(keys).size, 5, `round ${round}: each issue has one holder`);
    assert.deepEqual([...keys].sort(), list.map((item) => `issue:${item.issue}`).sort());
    for (const answer of lost) {
      assert.equal(answer.body.error.code, "no_candidate");
      assert.deepEqual(answer.body.skipped, { leased: list.map((item) => item.issue), lane_full: [] });
    }
    given.push(...keys);
  }
  const live = await listLeases(mf, agents[0], { base });
  assert.equal(live.body.leases.length, 50);
  assert.equal(new Set(given).size, 50);
  // Each given lease is one message. A refused call writes nothing.
  const log = await replay(mf, "?limit=500", { base });
  assert.equal(log.body.messages.length, 50);
});

test("six agents race for a lane with two slots: exactly two get an issue", async () => {
  const base = channel();
  const list = Array.from({ length: 6 }, (_, i) => c(i + 1));
  const agents = Array.from({ length: 6 }, (_, i) => `m5-worker-${i + 1}`);
  const answers = await Promise.all(
    agents.map((agent) => next(mf, agent, { candidates: list, limits: { bug: 2 } }, { base })),
  );
  assert.deepEqual(answers.map((answer) => answer.status).sort(), [201, 201, 409, 409, 409, 409]);
  const keys = answers
    .filter((answer) => answer.status === 201)
    .map((answer) => answer.body.key)
    .sort();
  assert.deepEqual(keys, ["issue:1", "issue:2"], "the two first issues of the pick order");
  const refused = answers.find((answer) => answer.status === 409).body;
  assert.deepEqual(refused.skipped, { leased: [1, 2], lane_full: [3, 4, 5, 6] });
  // `used` counts the GitHub claims that have no lane lease.
  const other = channel();
  const full = await next(
    mf,
    "m5-worker-1",
    { candidates: list, limits: { bug: 2 }, used: { bug: 2 } },
    { base: other },
  );
  assert.deepEqual([full.status, full.body.error.code], [409, "no_candidate"]);
  assert.equal((await listLeases(mf, "m5-worker-1", { base: other })).body.leases.length, 0);
});

test("a request that is sent again with its retry key gets the same lease", async () => {
  const base = channel();
  const body = { candidates: [c(1), c(2)], nonce: "retry-key-0001" };
  const first = await next(mf, "m5-worker-1", body, { base });
  const again = await next(mf, "m5-worker-1", body, { base });
  assert.deepEqual([first.status, again.status], [201, 200]);
  assert.deepEqual(again.body, first.body);
  assert.equal((await listLeases(mf, "m5-worker-1", { base })).body.leases.length, 1);
  assert.equal((await replay(mf, "", { base })).body.messages.length, 1, "the repeat writes no message");
});

test("bad requests get a clean error and take no lease", async () => {
  const base = channel();
  const good = { candidates: [c(1)], nonce: "retry-key-0002" };
  for (const [body, status, code] of [
    ["{", 400, "bad_request"],
    [{ candidates: [c(1)], nonce: "no" }, 400, "bad_request"],
    [{ ...good, holder: "m5-worker-9" }, 400, "bad_request"],
    [{ ...good, candidates: [{ issue: 1, lane: "bug", body: "text" }] }, 400, "bad_request"],
    [{ ...good, candidates: Array.from({ length: 51 }, (_, i) => c(i + 1)) }, 413, "too_large"],
  ]) {
    const answer = await next(mf, "m5-worker-1", body, { base });
    assert.deepEqual([answer.status, answer.body.error.code], [status, code], JSON.stringify(body).slice(0, 60));
  }
  const noToken = await mf.dispatchFetch(`${base}/next`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(good),
  });
  assert.equal(noToken.status, 401);
  await noToken.arrayBuffer();
  const get = await mf.dispatchFetch(`${base}/next`, { headers: auth() });
  assert.equal(get.status, 405);
  await get.arrayBuffer();
  const query = await mf.dispatchFetch(`${base}/next?token=x`, {
    method: "POST",
    headers: { ...auth(), "Content-Type": "application/json" },
    body: JSON.stringify(good),
  });
  assert.equal(query.status, 400);
  await query.arrayBuffer();
  const deep = await mf.dispatchFetch(`${base}/next/extra`, {
    method: "POST",
    headers: { ...auth(), "Content-Type": "application/json" },
    body: JSON.stringify(good),
  });
  assert.equal(deep.status, 404);
  await deep.arrayBuffer();
  assert.equal((await listLeases(mf, "m5-worker-1", { base })).body.leases.length, 0);
});
