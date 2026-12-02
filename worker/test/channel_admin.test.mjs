// Tests for channel token administration in local workerd, from docs/protocol.md section 13 and issue #42.

import { test } from "node:test";
import assert from "node:assert/strict";

import { BASE, replay, send } from "./support/broker.mjs";
import { issueToken, listTokens, revoke, startTokenBroker, tokenCall } from "./support/tokens.mjs";

test("a channel admin can manage tokens in its channel only", async (t) => {
  const { mf, secret, console: logs } = await startTokenBroker();
  t.after(() => mf.dispose());
  const other = { base: "http://localhost/v1/channels/example/other" };
  const team = await issueToken(mf, secret, "team-admin", "channel-admin");
  const worker = await issueToken(mf, team.token, "team-worker", "worker");
  const outside = await issueToken(mf, secret, "outside-worker", "worker", {}, other);

  const listed = await listTokens(mf, team.token);
  assert.equal(listed.status, 200);
  assert.deepEqual(new Set(listed.body.tokens.map((row) => row.token_id)), new Set([team.token_id, worker.token_id]));
  const identity = await mf.dispatchFetch(`${BASE}/identity`, { headers: { Authorization: `Bearer ${team.token}` } });
  assert.equal(identity.status, 200);
  assert.deepEqual(await identity.json(), { role: "channel-admin", agent: "team-admin" });
  assert.equal((await replay(mf, "", { token: team.token })).status, 403);
  assert.equal((await send(mf, { body: "denied" }, { token: team.token })).status, 403);
  for (const role of ["admin", "channel-admin", "bridge"]) {
    const denied = await tokenCall(mf, team.token, { body: { agent: "delegate", role } });
    assert.equal(denied.status, 403, `a channel-admin must not issue ${role}`);
  }
  assert.equal((await listTokens(mf, team.token, other)).status, 401);
  assert.equal((await tokenCall(mf, team.token, { ...other, body: { agent: "outside" } })).status, 401);
  assert.equal((await revoke(mf, team.token, { all: true }, other)).status, 401);
  assert.equal((await revoke(mf, team.token, { token_id: outside.token_id })).status, 404);
  assert.equal((await revoke(mf, team.token, { token_id: worker.token_id })).status, 200);
  assert.equal((await replay(mf, "", { token: worker.token, base: BASE })).status, 401);
  const killed = await revoke(mf, team.token, { all: true });
  assert.equal(killed.status, 200);
  assert.equal((await listTokens(mf, team.token)).status, 401);
  assert.equal((await replay(mf, "", { ...other, token: outside.token })).status, 200);

  const audit = logs()
    .split("\n")
    .filter((line) => line.startsWith("coor: audit "))
    .map((line) => JSON.parse(line.slice("coor: audit ".length)));
  const actor = `team-admin (token ${team.token_id})`;
  assert.ok(
    audit.some((row) => row.who === actor && row.what === "token_issue" && row.target.includes(worker.token_id)),
  );
  assert.ok(
    audit.some((row) => row.who === actor && row.what === "token_revoke" && row.target.includes(worker.token_id)),
  );
  for (const [what, ids] of [
    ["token_issue", [worker.token_id]],
    ["token_revoke", [worker.token_id]],
    ["kill_switch", killed.body.revoked],
  ]) {
    const row = audit.find((row) => row.who === actor && row.what === what);
    assert.equal(row?.channel, "neotech/camcraft");
    assert.deepEqual(row?.token_ids, ids);
  }
  for (const credential of [secret, team.token, worker.token, outside.token]) {
    assert.ok(!logs().includes(credential), "audit must omit credentials");
  }
});

// #214 finding 3: a bridge token takes leases for any github:<login>, so only the admin secret or an admin issues it.
test("only the admin secret or an admin token can issue a bridge token", async (t) => {
  const { mf, secret } = await startTokenBroker();
  t.after(() => mf.dispose());
  const team = await issueToken(mf, secret, "team-admin", "channel-admin");
  const admin = await issueToken(mf, secret, "full-admin", "admin");
  const denied = await tokenCall(mf, team.token, { body: { agent: "team-bridge", role: "bridge" } });
  assert.equal(denied.status, 403);
  assert.equal(denied.body.error.code, "forbidden");
  const listed = await listTokens(mf, secret);
  assert.ok(!listed.body.tokens.some((row) => row.agent === "team-bridge"), "a refused issue stores no token");
  assert.equal((await issueToken(mf, secret, "secret-bridge", "bridge")).role, "bridge");
  assert.equal((await issueToken(mf, admin.token, "admin-bridge", "bridge")).role, "bridge");
});

// #214 review note: a channel-admin issues from an allowlist, so a new role is refused until it is listed.
test("a channel admin issues only reader, sender, worker and coordinator tokens", async (t) => {
  const { mf, secret } = await startTokenBroker();
  t.after(() => mf.dispose());
  const team = await issueToken(mf, secret, "team-admin", "channel-admin");
  for (const role of ["reader", "sender", "worker", "coordinator"]) {
    assert.equal((await issueToken(mf, team.token, `team-${role}`, role)).role, role);
  }
  for (const role of ["admin", "channel-admin", "bridge", "console", "owner", "Admin", ""]) {
    const denied = await tokenCall(mf, team.token, { body: { agent: "team-other", role } });
    assert.ok([400, 403].includes(denied.status), `a channel-admin must not issue "${role}": ${denied.status}`);
  }
  const listed = await listTokens(mf, secret);
  assert.ok(!listed.body.tokens.some((row) => row.agent === "team-other"), "a refused issue stores no token");
});
