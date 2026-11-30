// Admin recovery and backup routes run in local workerd through Miniflare; HTTP edge validation and issue #20.

import assert from "node:assert/strict";
import { test } from "node:test";
import { BASE, heartbeat, listLeases, replay, send, take } from "./support/broker.mjs";
import { issueToken, startTokenBroker } from "./support/tokens.mjs";

async function operation(mf, token, path, value, method = value === undefined ? "GET" : "POST") {
  const response = await mf.dispatchFetch(`${BASE}/${path}`, {
    method,
    headers: {
      ...(token ? { Authorization: `Bearer ${token}` } : {}),
      ...(value === undefined ? {} : { "Content-Type": "application/json" }),
    },
    ...(value === undefined ? {} : { body: JSON.stringify(value) }),
  });
  return { status: response.status, headers: response.headers, body: await response.json() };
}

test("admin exports and restores an empty local broker without copying credentials", async (t) => {
  const source = await startTokenBroker();
  const target = await startTokenBroker();
  t.after(() => Promise.all([source.mf.dispose(), target.mf.dispose()]));
  const admin = await issueToken(source.mf, source.secret, "admin", "admin");
  const destination = await issueToken(target.mf, target.secret, "admin", "admin");
  const nonce = "restore-roundtrip-0001";
  const sent = await send(source.mf, { body: "message", nonce }, { token: admin.token });
  assert.equal(sent.status, 201);
  const message = await sent.json();
  const held = await take(source.mf, undefined, { key: "issue:20", kind: "work" }, { token: admin.token });
  assert.equal(held.status, 201);
  const snapshot = await operation(source.mf, admin.token, "backup/export");
  assert.equal(snapshot.status, 200);
  assert.equal(snapshot.headers.get("Cache-Control"), "no-store");
  const serialized = JSON.stringify(snapshot.body);
  assert.ok(!serialized.includes(source.secret) && !serialized.includes(admin.token));
  const restored = await operation(target.mf, destination.token, "backup/restore", snapshot.body);
  assert.equal(restored.status, 200);
  const page = await replay(target.mf, "", { token: destination.token });
  assert.equal(page.body.last_seq, snapshot.body.last_seq);
  assert.deepEqual(page.body.messages[0], message);
  assert.equal(
    (await listLeases(target.mf, undefined, { token: destination.token })).body.leases[0].expires_at,
    held.body.expires_at,
  );
  assert.equal((await send(target.mf, { body: "message", nonce }, { token: destination.token })).status, 200);
  assert.equal((await replay(target.mf, "", { token: admin.token })).status, 401);
  assert.equal((await operation(target.mf, destination.token, "backup/restore", snapshot.body)).status, 409);
});

test("operations require full admin permission and block lease changes during an outage", async (t) => {
  const broker = await startTokenBroker();
  t.after(() => broker.mf.dispose());
  const admin = await issueToken(broker.mf, broker.secret, "admin", "admin");
  const worker = await issueToken(broker.mf, broker.secret, "worker", "worker");
  const reader = await issueToken(broker.mf, broker.secret, "reader", "reader");
  const channelAdmin = await issueToken(broker.mf, broker.secret, "channel-admin", "channel-admin");
  for (const token of [worker.token, reader.token, channelAdmin.token]) {
    assert.equal((await operation(broker.mf, token, "backup/export")).status, 403);
    assert.equal((await operation(broker.mf, token, "backup/restore", {})).status, 403);
    assert.equal((await operation(broker.mf, token, "recovery/begin", { id: "outage-0001" })).status, 403);
  }
  assert.equal((await operation(broker.mf, undefined, "backup/export")).status, 401);
  assert.equal(
    (await take(broker.mf, undefined, { key: "issue:20", kind: "work" }, { token: worker.token })).status,
    201,
  );
  assert.equal(
    (await operation(broker.mf, admin.token, "recovery/begin", { id: "outage-0001", started: 0 })).status,
    409,
  );
  assert.equal((await operation(broker.mf, admin.token, "recovery/begin", { id: "outage-0001" })).status, 200);
  assert.equal((await operation(broker.mf, admin.token, "backup/export")).status, 409);
  assert.equal(
    (await take(broker.mf, undefined, { key: "issue:21", kind: "work" }, { token: worker.token })).status,
    503,
  );
  assert.equal((await heartbeat(broker.mf, undefined, { token: worker.token })).status, 503);
  assert.equal((await operation(broker.mf, admin.token, "recovery/end", { id: "outage-0001" })).status, 200);
  assert.equal(
    (await take(broker.mf, undefined, { key: "issue:21", kind: "work" }, { token: worker.token })).status,
    201,
  );
  const messages = (await replay(broker.mf, "", { token: admin.token })).body.messages;
  assert.ok(messages.some(({ event }) => event === "github_recovery_unavailable"));
  const before = messages.length;
  assert.equal((await operation(broker.mf, admin.token, "recovery/end", { id: "unknown-0001" })).status, 409);
  assert.equal((await operation(broker.mf, admin.token, "recovery/end", { id: "outage-0001" })).status, 200);
  assert.equal((await replay(broker.mf, "", { token: admin.token })).body.messages.length, before);
});
