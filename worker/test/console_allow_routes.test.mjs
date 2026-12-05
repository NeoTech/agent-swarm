// Console allow-list routes of NeoTech/agent-swarm#121 through the Worker, with a fake GitHub API (GitHub REST repository permissions); local Miniflare only.

import assert from "node:assert/strict";
import { test } from "node:test";
import { setup } from "./support/console.mjs";
import { issueToken } from "./support/tokens.mjs";

const WRITER = { pull: true, push: true, maintain: false, admin: false };
const OUTSIDER = { pull: true, push: false, maintain: false, admin: false };

test("the allow-list admits a write collaborator only while the login is on it and GitHub reports write", async (t) => {
  const { mf, secret, call, login, permission, lines } = await setup(t);
  const allow = (value, bearer = secret) => call("login/console", bearer, { login: "ExampleUser", allow: value });
  permission(WRITER);
  assert.equal((await login()).status, 403, "a writer that is not on the list is refused");

  const added = await allow(true);
  assert.equal(added.status, 200);
  assert.deepEqual(await added.json(), { login: "ExampleUser", allowed: true, changed: true });
  const listed = await (await call("login/console", secret)).json();
  assert.deepEqual(
    listed.logins.map((row) => [row.login, row.added_by]),
    [["ExampleUser", "admin secret"]],
  );

  const answer = await login();
  assert.equal(answer.status, 201, "an allow-listed writer gets a console session");
  const session = await answer.json();
  assert.equal((await call("console?after=0", session.token)).status, 200);
  // A console session cannot change the list, also not for its own login.
  for (const change of [
    { login: "OtherUser", allow: true },
    { login: "ExampleUser", allow: false },
  ])
    assert.equal((await call("login/console", session.token, change)).status, 403, JSON.stringify(change));
  assert.deepEqual(
    (await (await call("login/console", secret)).json()).logins.map((row) => row.login),
    ["ExampleUser"],
    "the console session changed nothing",
  );
  const refreshed = await login({}, session.token);
  assert.equal(refreshed.status, 201, "a refresh checks the list again and admits");
  const current = await refreshed.json();

  permission(OUTSIDER);
  assert.equal((await login()).status, 403, "a non-collaborator on the list is refused");
  assert.equal((await login({}, current.token)).status, 403, "a refresh without write is refused");

  permission(WRITER);
  assert.equal((await allow(false)).status, 200);
  const ended = await call("console?after=0", current.token);
  // #303: the removed login is suspended at its next request, not revoked.
  assert.equal(ended.status, 403, "the removed login is suspended at its next request");
  const refusal = (await ended.json()).error;
  assert.equal(refusal.code, "session_suspended");
  assert.match(refusal.message, /^session suspended: .*not on the console allow-list/);
  assert.equal((await login()).status, 403, "the removed login cannot sign in again");

  const audit = await issueToken(mf, secret, "auditor", "admin");
  for (const op of ["console_allow", "console_deny"]) {
    const read = await call(`audit?op=${op}`, audit.token);
    assert.equal(read.status, 200);
    const [entry] = (await read.json()).entries;
    assert.equal(entry.who, "admin secret");
    assert.equal(entry.target, "console access for github:ExampleUser");
  }
  assert.ok(lines.join("").includes('"what":"console_allow"'), "the Worker log has the audit line");
});

test("only a broker admin changes the allow-list and the route checks its input", async (t) => {
  const { mf, secret, call } = await setup(t);
  const channelAdmin = await issueToken(mf, secret, "ops", "channel-admin");
  const admin = await issueToken(mf, secret, "boss", "admin");
  const worker = await issueToken(mf, secret, "worker-one", "worker");
  const body = { login: "ExampleUser", allow: true };
  assert.equal((await call("login/console", channelAdmin.token, body)).status, 403);
  assert.equal((await call("login/console", channelAdmin.token)).status, 200, "a channel-admin can read it");
  assert.equal((await call("login/console", worker.token, body)).status, 403);
  assert.equal((await call("login/console", worker.token)).status, 403);
  assert.equal((await call("login/console", undefined, body)).status, 401);
  assert.equal((await call("login/console", admin.token, body)).status, 200);
  assert.equal((await call("login/console", secret, "{not json")).status, 400);
  assert.equal((await call("login/console", secret, { login: "x/y", allow: true })).status, 400);
  assert.equal((await call("login/console", secret, "x".repeat(2000))).status, 413);
  assert.equal((await call("login/console?x=1", secret)).status, 400);
  assert.equal((await call("login/console", secret, undefined, "DELETE")).status, 405);
  const { logins } = await (await call("login/console", secret)).json();
  assert.deepEqual(
    logins.map((row) => row.added_by),
    [`boss (token ${admin.token_id})`],
  );
});
