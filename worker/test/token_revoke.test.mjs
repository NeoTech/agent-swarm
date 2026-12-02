// Local tests of token revocation of NeoTech/agent-swarm#6 in workerd through Miniflare: a revoke works at once, rotation, revoke by agent and the kill switch. Split from tokens.test.mjs (400-line rule). Each secret and each token is made in the test run. No Cloudflare account is used.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { openStream, replay, send } from "./support/broker.mjs";
import { issueToken, listTokens, revoke, startTokenBroker, tokenCall } from "./support/tokens.mjs";

let mf;
let secret;
before(async () => {
  ({ mf, secret } = await startTokenBroker());
});
after(async () => {
  await mf?.dispose();
});

const channel = (name) => `http://localhost/v1/channels/NeoTech/${name}`;
const code = async (resPromise) => {
  const res = await resPromise;
  const body = await res.json();
  return [res.status, body.error?.code ?? null];
};

test("a revoked token can no longer send or monitor, at once", async () => {
  const base = channel("revoke");
  const victim = await issueToken(mf, secret, "m5-worker-1", "worker", {}, { base });
  const other = await issueToken(mf, secret, "m5-worker-2", "worker", {}, { base });
  const stream = await openStream(mf, { token: victim.token, base, subscribe: 0 });
  const kept = await openStream(mf, { token: other.token, base, subscribe: 0 });
  assert.equal((await send(mf, { body: "before" }, { token: victim.token, base })).status, 201);
  await stream.until(() => stream.messages().length === 1, "the message before the revoke");

  const res = await revoke(mf, secret, { token_id: victim.token_id }, { base });
  assert.deepEqual([res.status, res.body], [200, { revoked: [victim.token_id] }]);
  await stream.until(() => stream.closeCode() !== null, "the stream of the revoked token closes");
  assert.equal(stream.closeCode(), 4401);

  assert.deepEqual(await code(send(mf, { body: "after" }, { token: victim.token, base })), [401, "unauthorized"]);
  const read = await replay(mf, "", { token: victim.token, base });
  assert.deepEqual([read.status, read.body.error.message], [401, "the token is revoked"]);
  await assert.rejects(openStream(mf, { token: victim.token, base }), /HTTP 401/);

  // The other agent still works and saw no message of the revoked token after the revoke.
  assert.equal((await send(mf, { body: "from the other" }, { token: other.token, base })).status, 201);
  await kept.until(() => kept.messages().length === 2, "the other stream stays open");
  assert.deepEqual(
    kept.messages().map((m) => m.body),
    ["before", "from the other"],
  );
  assert.equal(stream.messages().length, 1, "the closed stream got no more messages");
  assert.equal(kept.closeCode(), null);
  kept.close();
  assert.deepEqual((await revoke(mf, secret, { token_id: victim.token_id }, { base })).body, { revoked: [] });
});

test("rotation: the new token works before and after the revoke of the old one", async () => {
  const base = channel("rotate");
  const old = await issueToken(mf, secret, "m5-worker-1", "worker", {}, { base });
  const next = await issueToken(mf, secret, "m5-worker-1", "worker", {}, { base });
  assert.equal((await send(mf, { body: "old" }, { token: old.token, base })).status, 201);
  assert.equal((await send(mf, { body: "new" }, { token: next.token, base })).status, 201);
  await revoke(mf, secret, { token_id: old.token_id }, { base });
  assert.equal((await send(mf, { body: "old again" }, { token: old.token, base })).status, 401);
  const stored = await (await send(mf, { body: "new again" }, { token: next.token, base })).json();
  assert.deepEqual([stored.from, stored.seq], ["m5-worker-1", 3]);
  const states = (await listTokens(mf, secret, { base })).body.tokens.map((t) => [t.token_id, t.state]);
  assert.deepEqual(
    states.sort(),
    [
      [old.token_id, "revoked"],
      [next.token_id, "live"],
    ].sort(),
  );
});

test("revoke by agent ends each token of that agent; the kill switch ends each token of the channel", async () => {
  const base = channel("kill");
  const admin = await issueToken(mf, secret, "m5-coordinator", "admin", {}, { base });
  const a1 = await issueToken(mf, admin.token, "m5-worker-1", "worker", {}, { base });
  const a2 = await issueToken(mf, admin.token, "m5-worker-1", "reader", {}, { base });
  const b = await issueToken(mf, admin.token, "m5-worker-2", "worker", {}, { base });
  const works = async (t) => (await replay(mf, "", { token: t.token, base })).status === 200;
  const streams = [
    await openStream(mf, { token: a2.token, base, subscribe: 0 }),
    await openStream(mf, { token: b.token, base, subscribe: 0 }),
  ];

  const byAgent = await revoke(mf, admin.token, { agent: "m5-worker-1" }, { base });
  assert.deepEqual(byAgent.body.revoked.sort(), [a1.token_id, a2.token_id].sort());
  assert.deepEqual([await works(a1), await works(a2), await works(b), await works(admin)], [false, false, true, true]);
  await streams[0].until(() => streams[0].closeCode() === 4401, "the stream of the agent closes");
  assert.equal(streams[1].closeCode(), null);

  const all = await revoke(mf, admin.token, { all: true }, { base });
  assert.deepEqual(all.body.revoked.sort(), [b.token_id, admin.token_id].sort());
  assert.deepEqual([await works(b), await works(admin)], [false, false]);
  await streams[1].until(() => streams[1].closeCode() === 4401, "each stream closes");
  assert.equal(
    (await tokenCall(mf, admin.token, { base, body: { agent: "x", role: "admin" } })).status,
    401,
    "the revoked admin token cannot issue",
  );
  // A different channel is not changed, and the admin secret can issue again.
  const elsewhere = await issueToken(mf, secret, "m5-worker-1", "worker", {}, { base: channel("kill-other") });
  await revoke(mf, secret, { all: true }, { base });
  assert.equal((await replay(mf, "", { token: elsewhere.token, base: channel("kill-other") })).status, 200);
  const again = await issueToken(mf, secret, "m5-worker-1", "worker", {}, { base });
  assert.equal(await works(again), true);
});
