// Channel audit access tests for docs/permissions.md, section 5, in local workerd through Miniflare.

import assert from "node:assert/strict";
import { test } from "node:test";
import { AuditLog, MAX_AUDIT_ENTRIES } from "../dist/audit.js";
import { storage } from "./support/sqlite.mjs";
import { release, take } from "./support/broker.mjs";
import { issueToken, revoke, startTokenBroker, tokenCall } from "./support/tokens.mjs";

const BASE = "http://localhost/v1/channels/example/audit";

test("audit history records permitted changes and is private to coordinators, admins and channel-admins in its channel", async (t) => {
  const { mf, secret } = await startTokenBroker();
  t.after(() => mf.dispose());
  const base = BASE;
  const other = `${BASE}-other`;
  const read = (token, url = `${base}/audit`, method = "GET") =>
    mf.dispatchFetch(url, { method, headers: token === undefined ? {} : { Authorization: `Bearer ${token}` } });
  const tokens = {};
  for (const role of ["reader", "sender", "worker", "coordinator", "admin", "channel-admin"]) {
    tokens[role] = await issueToken(mf, secret, `agent-${role}`, role, {}, { base });
  }
  const coordinator = tokens.coordinator.token;
  const admin = tokens.admin.token;

  const lease = { key: "issue:7", kind: "work" };
  assert.equal((await take(mf, undefined, lease, { base, token: tokens.worker.token })).status, 201);
  assert.equal((await release(mf, undefined, lease.key, { base, token: coordinator })).status, 400);
  assert.equal((await release(mf, undefined, lease.key, { base, token: coordinator, reason: secret })).status, 400);
  assert.equal(
    (await release(mf, undefined, lease.key, { base, token: coordinator, reason: "session ended" })).status,
    200,
  );
  const request = { agent: "new-reader", role: "reader" };
  assert.equal((await tokenCall(mf, admin, { base, body: { ...request, reason: secret } })).status, 400);
  const issued = await issueToken(mf, admin, request.agent, request.role, { reason: "role changed" }, { base });
  const target = { token_id: tokens.worker.token_id };
  assert.equal((await read(tokens.worker.token)).status, 403);
  assert.equal((await revoke(mf, admin, { ...target, reason: secret }, { base })).status, 400);
  assert.equal((await revoke(mf, admin, { ...target, reason: "old role ended" }, { base })).status, 200);

  for (const role of ["reader", "sender"]) {
    const response = await read(tokens[role].token);
    assert.deepEqual([response.status, (await response.json()).error.code], [403, "forbidden"], role);
  }
  for (const token of [undefined, secret, tokens.worker.token]) assert.equal((await read(token)).status, 401);
  const otherAdmin = await issueToken(mf, secret, "other-admin", "admin", {}, { base: other });
  assert.equal((await read(coordinator, `${other}/audit`)).status, 401);
  const otherHistory = await (await read(otherAdmin.token, `${other}/audit`)).json();
  assert.equal(otherHistory.entries.length, 1);
  assert.equal(otherHistory.entries[0].channel, "example/audit-other");
  // The Worker passes the limit to the channel object (NeoTech/agent-swarm#164).
  const one = await (await read(coordinator, `${base}/audit?limit=1`)).json();
  assert.deepEqual([one.entries.length, one.entries[0].what, one.more], [1, "token_revoke", true]);
  for (const bad of ["limit=0", "limit=5001", "page=2"])
    assert.equal((await read(coordinator, `${base}/audit?${bad}`)).status, 400, bad);
  // A token of a different channel is unknown here, also a channel-admin token.
  const otherChannelAdmin = await issueToken(mf, secret, "other-channel-admin", "channel-admin", {}, { base: other });
  assert.equal((await read(otherChannelAdmin.token)).status, 401);
  assert.equal((await read(otherChannelAdmin.token, `${other}/audit`)).status, 200);
  assert.equal((await read(coordinator, `${base}/audit`, "POST")).status, 405);

  for (const token of [coordinator, admin, tokens["channel-admin"].token]) {
    const response = await read(token);
    assert.equal(response.status, 200);
    assert.equal(response.headers.get("Cache-Control"), "no-store");
    const body = await response.text();
    for (const credential of [secret, issued.token, ...Object.values(tokens).map((entry) => entry.token)])
      assert.ok(!body.includes(credential), "audit response excludes credentials");
    const { entries } = JSON.parse(body);
    assert.deepEqual(
      entries.map(({ what }) => what),
      ["token_revoke", "token_issue", "forced_release", ...Array(6).fill("token_issue")],
    );
    const [revoked, created, forced] = entries;
    assert.deepEqual(revoked.token_ids, [tokens.worker.token_id]);
    assert.equal(revoked.why, "old role ended");
    assert.equal(created.channel, "example/audit");
    assert.deepEqual(created.token_ids, [issued.token_id]);
    assert.equal(created.why, "role changed");
    assert.equal(forced.who, `agent-coordinator (token ${tokens.coordinator.token_id})`);
    assert.equal(forced.target, "lease issue:7 of agent-worker");
    assert.equal(forced.why, "session ended");
    assert.equal(new Date(forced.when).toISOString(), forced.when);
  }

  assert.equal((await revoke(mf, secret, { all: true }, { base })).status, 200);
  assert.equal((await read(coordinator)).status, 401);
  const replacement = await issueToken(mf, secret, "replacement", "coordinator", {}, { base });
  const { entries } = await (await read(replacement.token)).json();
  assert.equal(entries[1].what, "kill_switch");
});

test("audit storage keeps the newest 5,000 entries and rolls back with the operation", async () => {
  const db = storage();
  const log = new AuditLog(db);
  const start = Date.parse("2026-12-01T00:00:00Z");
  for (let n = 0; n < MAX_AUDIT_ENTRIES + 2; n++) {
    db.transactionSync(() => log.record("agent", "forced_release", `lease issue:${n}`, null, start + n));
  }
  db.failOn = "DELETE FROM audit_entries";
  assert.throws(() => db.transactionSync(() => log.record("agent", "forced_release", "failed", null, start)));
  const reopened = new AuditLog(db);
  const entries = reopened.entries({}, start + MAX_AUDIT_ENTRIES);
  assert.equal(entries.length, MAX_AUDIT_ENTRIES);
  assert.equal(entries[0].target, `lease issue:${MAX_AUDIT_ENTRIES + 1}`);
  assert.equal(entries.at(-1).target, "lease issue:2");
});
