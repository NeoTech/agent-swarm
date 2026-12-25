// Tests of the account id of an access request (NeoTech/agent-swarm#657; docs/protocol.md, section 17) in Miniflare with a mock GitHub REST API. No Cloudflare account is used.
import assert from "node:assert/strict";
import { mkdtemp, readdir, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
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

test("each earlier login of an account needs the account id, also when the account renamed first (#659)", async (t) => {
  const { secret, account, exchange, access } = await outsideBroker(t);
  // One account with three logins in turn. No other account has them at that time.
  assert.equal((await exchange(account("One", 60), {})).status, 202);
  for (const name of ["Two", "Three"])
    assert.equal((await exchange(account(name, 60), {})).body.error.code, "access_pending");
  for (const [name, id] of [
    ["One", 61],
    ["Two", 62],
  ]) {
    assert.equal((await exchange(account(name, id), {})).status, 202);
    const byLogin = await access(secret, approve(name));
    assert.deepEqual([byLogin.status, byLogin.body.error?.code], [409, "access_conflict"], name);
    assert.match(byLogin.body.error.message, new RegExp(`id--${id}`));
    assert.equal((await access(secret, approve(`id--${id}`))).status, 200);
  }
  // Only this account had its login of now.
  assert.equal((await access(secret, approve("Three"))).status, 200);
});

test("the table of #657 gets the new key and keeps its rows (#659)", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "coor-access-former-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  // The end of the subtest stops its broker.
  await t.test("a first broker stores a request", async (first) => {
    const old = await outsideBroker(first, { persist: dir });
    assert.equal((await old.exchange(old.account("Now", 70), {})).status, 202);
  });
  let changed = 0;
  for (const entry of await readdir(dir, { recursive: true })) {
    if (!entry.endsWith(".sqlite")) continue;
    const db = new DatabaseSync(join(dir, entry));
    if (db.prepare("SELECT 1 FROM sqlite_master WHERE name = 'access_former'").get() !== undefined) {
      db.exec("DROP TABLE access_former");
      db.exec("CREATE TABLE access_former (account INTEGER PRIMARY KEY, login TEXT NOT NULL COLLATE NOCASE)");
      db.exec("INSERT INTO access_former VALUES (70, 'Before')");
      changed += 1;
    }
    db.close();
  }
  assert.ok(changed > 0, "a stored table has the old key");
  const { secret, account, exchange, access } = await outsideBroker(t, { persist: dir });
  assert.equal((await exchange(account("Later", 70), {})).body.error.code, "access_pending");
  for (const [name, id] of [
    ["before", 71],
    ["now", 72],
  ]) {
    assert.equal((await exchange(account(name, id), {})).status, 202);
    assert.equal((await access(secret, approve(name))).body.error?.code, "access_conflict", name);
  }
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
