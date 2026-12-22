// Tests in workerd through Miniflare: a release that names an old lease_id does not end the new lease of the key, for a worker, a coordinator and an admin, also as a repeat (NeoTech/agent-swarm#566). No Cloudflare account is used.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { listLeases, release, replay, take } from "./support/broker.mjs";
import { issueToken, startTokenBroker } from "./support/tokens.mjs";

const base = "http://localhost/v1/channels/NeoTech/exact-release";
const KEY = "file:pr/51";
const body = { key: KEY, kind: "file", pr: 51 };

let broker;
before(async () => {
  broker = await startTokenBroker();
});
after(async () => {
  await broker?.mf.dispose();
});

test("an old lease_id releases nothing, whatever the role of the caller, and writes no message", async () => {
  const { mf, secret } = broker;
  const tokenOf = async (agent, role) => (await issueToken(mf, secret, agent, role, {}, { base })).token;
  const other = await tokenOf("agent-other", "worker");
  for (const role of ["worker", "coordinator", "admin"]) {
    const token = await tokenOf(`agent-${role}`, role);
    const drop = (leaseId, reason) => release(mf, undefined, KEY, { token, base, leaseId, reason });
    const old = (await take(mf, undefined, body, { token, base })).body.lease_id;
    const done = await drop(old);
    assert.deepEqual([done.status, done.body.lease_id], [200, old], role);
    assert.deepEqual([(await drop(old)).status, role], [404, role], "a repeat while the key is free");

    const next = (await take(mf, undefined, body, { token: other, base })).body.lease_id;
    const before = (await replay(mf, "", { token: other, base })).body.last_seq;
    for (const reason of [undefined, "cleanup"]) {
      const late = await drop(old, reason);
      assert.deepEqual([late.status, late.body.error?.code], [409, "lease_changed"], `${role} ${reason}`);
      assert.deepEqual([late.body.lease.holder, late.body.lease.lease_id], ["agent-other", next]);
    }
    const live = (await listLeases(mf, undefined, { token: other, base })).body.leases;
    assert.deepEqual(
      live.map((lease) => [lease.holder, lease.lease_id]),
      [["agent-other", next]],
      role,
    );
    assert.equal((await replay(mf, "", { token: other, base })).body.last_seq, before, "no release message");
    assert.equal((await release(mf, undefined, KEY, { token: other, base, leaseId: next })).status, 200);
  }
});

test("a bad lease_id is refused and the lease stays", async () => {
  const { mf, secret } = broker;
  const { token } = await issueToken(mf, secret, "agent-bad", "worker", {}, { base });
  assert.equal((await take(mf, undefined, body, { token, base })).status, 201);
  for (const leaseId of ["", "a b", "x".repeat(101)]) {
    const bad = await release(mf, undefined, KEY, { token, base, leaseId });
    assert.deepEqual([bad.status, bad.body.error?.code], [400, "bad_request"], leaseId);
  }
  assert.equal((await listLeases(mf, undefined, { token, base })).body.leases.length, 1);
  assert.equal((await release(mf, undefined, KEY, { token, base })).status, 200, "no lease_id: as before");
});
