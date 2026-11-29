// Lease race tests in local workerd through Miniflare, for the lease rules in docs/protocol.md.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { listLeases, replay, startBroker, take } from "./support/broker.mjs";

let mf;
before(async () => {
  mf = await startBroker();
});
after(async () => {
  await mf?.dispose();
});

let channels = 0;
const channel = () => `http://localhost/v1/channels/NeoTech/lease-race-${++channels}`;
const work = (n) => ({ key: `issue:${n}`, kind: "work" });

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
