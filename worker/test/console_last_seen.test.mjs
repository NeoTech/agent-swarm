// Console activity on authenticated renewals and heartbeats; Cloudflare Durable Objects and WHATWG Fetch APIs, local Miniflare only.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { BASE, heartbeat, openStream, startBroker, take } from "./support/broker.mjs";
import { issueToken, newAdminSecret, revoke } from "./support/tokens.mjs";
import { waitFor } from "./support/wait.mjs";

async function setup(t) {
  const secret = newAdminSecret();
  const password = randomBytes(32).toString("base64url");
  const mf = await startBroker({
    devAuth: false,
    bindings: {
      COOR_ADMIN_SECRET: secret,
      COOR_WEB_CONSOLE_VIEW: `observer:${createHash("sha256").update(password).digest("hex")}`,
    },
  });
  t.after(() => mf.dispose());
  const snapshot = async () => {
    const response = await mf.dispatchFetch(`${BASE.replace("http:", "https:")}/console?after=0`, {
      headers: { Authorization: `Basic ${Buffer.from(`observer:${password}`).toString("base64")}` },
    });
    assert.equal(response.status, 200);
    return response.json();
  };
  // Issue #219: wait until the broker clock (`broker_time` of a viewer snapshot, which moves no Last seen)
  // is past `ms`. Then an action of the agent must give a later Last seen, on any runner speed.
  const clockPast = (ms) =>
    waitFor(
      async () => (await snapshot()).broker_time > ms,
      `the broker clock moves past ${new Date(ms).toISOString()}`,
    );
  return { mf, secret, snapshot, clockPast };
}

const seen = (snapshot, id) => Date.parse(snapshot.agents.find((agent) => agent.agent_id === id).last_seen);

test("renewing a held lease moves console Last seen without adding a message", async (t) => {
  const { mf, secret, snapshot, clockPast } = await setup(t);
  const worker = await issueToken(mf, secret, "renew-worker", "worker");
  const input = { key: "issue:143", kind: "work", modules: [] };
  assert.equal((await take(mf, worker.agent, input, { token: worker.token })).status, 201);
  const before = await snapshot();
  await clockPast(seen(before, worker.agent));
  const renewed = await take(mf, worker.agent, input, { token: worker.token });
  assert.equal(renewed.status, 200);
  const after = await snapshot();
  assert.ok(seen(after, worker.agent) > seen(before, worker.agent), "renew must advance Last seen");
  assert.ok(after.leases[0].expires_ms > before.leases[0].expires_ms);
  assert.equal(after.leases[0].taken_ms, before.leases[0].taken_ms);
  assert.equal(after.last_seq, before.last_seq, "renew must not add a channel message");
});

test("HTTP lease heartbeat moves console Last seen without an activity event", async (t) => {
  const { mf, secret, snapshot, clockPast } = await setup(t);
  const worker = await issueToken(mf, secret, "http-worker", "worker");
  assert.equal(
    (await take(mf, worker.agent, { key: "issue:143", kind: "work", modules: [] }, { token: worker.token })).status,
    201,
  );
  const before = await snapshot();
  await clockPast(seen(before, worker.agent));
  assert.equal((await heartbeat(mf, worker.agent, { token: worker.token })).status, 200);
  const after = await snapshot();
  assert.ok(seen(after, worker.agent) > seen(before, worker.agent), "HTTP heartbeat must advance Last seen");
  assert.ok(after.leases[0].expires_ms > before.leases[0].expires_ms);
  assert.equal(after.last_seq, before.last_seq);
  assert.deepEqual(after.activity, before.activity);
});

test("stream heartbeat moves console Last seen for workers and readers", async (t) => {
  const { mf, secret, snapshot, clockPast } = await setup(t);
  for (const role of ["worker", "reader"]) {
    const agent = await issueToken(mf, secret, `stream-${role}`, role);
    const stream = await openStream(mf, { token: agent.token, subscribe: 0 });
    t.after(() => {
      if (stream.closeCode() === null) stream.close();
    });
    const before = await snapshot();
    await clockPast(seen(before, agent.agent));
    stream.ws.send(JSON.stringify({ op: "heartbeat" }));
    await stream.until((frames) => frames.some((frame) => frame.op === "heartbeat"), "heartbeat reply");
    const after = await snapshot();
    const reply = stream.frames.find((frame) => frame.op === "heartbeat");
    assert.ok(seen(after, agent.agent) > seen(before, agent.agent), `${role} heartbeat must advance Last seen`);
    assert.equal(seen(after, agent.agent), Date.parse(reply.now));
    assert.equal(after.last_seq, before.last_seq);
    assert.deepEqual(after.activity, before.activity);
  }
});

// Issue #150: the snapshot marks an agent whose tokens are all revoked; it holds no token detail.
test("console snapshot gives token_state live, then ended after revoke", async (t) => {
  const { mf, secret, snapshot } = await setup(t);
  const worker = await issueToken(mf, secret, "retired-worker", "worker");
  assert.equal(
    (await take(mf, worker.agent, { key: "issue:150", kind: "work", modules: [] }, { token: worker.token })).status,
    201,
  );
  const row = async () => (await snapshot()).agents.find((agent) => agent.agent_id === worker.agent);
  assert.equal((await row()).token_state, "live");
  assert.equal((await revoke(mf, secret, { agent: worker.agent })).status, 200);
  const ended = await row();
  assert.equal(ended.token_state, "ended");
  assert.ok(!JSON.stringify(ended).includes(worker.token_id), "the viewer snapshot must not hold a token id");
});
