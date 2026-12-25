// Tests of the account id of an access request (NeoTech/agent-swarm#657; docs/protocol.md, section 17) in Miniflare with a mock GitHub REST API. No Cloudflare account is used.
import assert from "node:assert/strict";
import { test } from "node:test";
import { approve, outsideBroker } from "./support/outside_broker.mjs";

test("a decision stays with its account id when a different account gets the login", async (t) => {
  const { secret, account, exchange, access } = await outsideBroker(t);
  assert.equal((await exchange(account("First", 40), {})).status, 202);
  assert.equal((await access(secret, { action: "deny", login: "First" })).status, 200);
  assert.equal((await exchange(account("First", 41), {})).status, 202);
  // The first account has a new login: its decision is still there.
  const again = await exchange(account("Renamed", 40), {});
  assert.deepEqual([again.status, again.body.error?.code], [403, "access_denied"]);
  const rows = (await access(secret)).body.requests.map((row) => [row.login, row.github_id, row.state]);
  assert.deepEqual(rows, [
    ["First", 41, "pending"],
    ["Renamed", 40, "denied"],
  ]);
});

test("an admin approves a request by the account id, also when two accounts had the login", async (t) => {
  const { secret, account, exchange, access } = await outsideBroker(t);
  assert.equal((await exchange(account("Shared", 50), {})).status, 202);
  assert.equal((await exchange(account("Shared", 51), {})).status, 202);
  const byLogin = await access(secret, approve("Shared"));
  assert.deepEqual([byLogin.status, byLogin.body.error?.code], [409, "access_conflict"]);
  assert.match(byLogin.body.error.message, /id--51/);
  // The first request waits under the name of its account id. The name has the form that each CLI sends.
  const first = await access(secret, approve("id--50"));
  assert.deepEqual([first.status, first.body.state], [200, "approved"]);
  assert.equal((await exchange(account("NewName", 50), {})).status, 201);
  assert.equal((await exchange(account("Shared", 51), {})).body.error.code, "access_pending");
  assert.equal((await access(secret, approve("id--51"))).status, 200);
  assert.equal((await exchange(account("Shared", 51), {})).status, 201);
  // Each action takes the name, and an unknown id is no request.
  assert.equal((await access(secret, { action: "revoke", login: "id--50" })).body.state, "revoked");
  assert.equal((await access(secret, { action: "deny", login: "id--52" })).status, 404);
});
