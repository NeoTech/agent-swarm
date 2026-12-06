// Access requests of outside GitHub accounts (#336) in Miniflare with a mock GitHub REST API: request, approve, deny, revoke.

import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { test } from "node:test";
import { Response } from "miniflare";

import { BASE, send, startBroker } from "./support/broker.mjs";
import { issueToken, listTokens, newAdminSecret } from "./support/tokens.mjs";
import { waitForLog } from "./support/wait.mjs";

const channel = BASE.replace("http:", "https:");
const client = "testclient";
const random = () => randomBytes(24).toString("hex");
const DAY = 86_400_000;

/** A broker with GitHub login on. Each GitHub token maps to one account; `repo` is the repository answer. */
async function outsideBroker(t) {
  const secret = newAdminSecret();
  const appSecret = random();
  const users = new Map();
  const repo = { private: false, permissions: { pull: true, push: false, maintain: false, admin: false } };
  const lines = [];
  const collect = (stream) => stream.on("data", (chunk) => lines.push(String(chunk)));
  const mf = await startBroker({
    devAuth: false,
    bindings: { COOR_ADMIN_SECRET: secret, COOR_GITHUB_CLIENT_ID: client, COOR_GITHUB_CLIENT_SECRET: appSecret },
    stdio: (out, err) => {
      collect(out);
      collect(err);
    },
    outboundService: async (req) => {
      const url = new URL(req.url);
      if (url.pathname === `/applications/${client}/token`) {
        const user = users.get((await req.json()).access_token);
        return user === undefined ? new Response(null, { status: 404 }) : Response.json({ user });
      }
      return Response.json({ full_name: "NeoTech/Camcraft", ...repo });
    },
  });
  t.after(() => mf.dispose());
  const on = await mf.dispatchFetch(`${channel}/login/config`, {
    method: "PUT",
    headers: { Authorization: `Bearer ${secret}`, "Content-Type": "application/json" },
    body: '{"login":"on"}',
  });
  assert.equal(on.status, 200);
  const account = (login, id) => {
    const token = `gho_${random()}`;
    users.set(token, { login, id });
    return token;
  };
  const exchange = async (github, body = {}, previous) => {
    const answer = await mf.dispatchFetch(`${channel}/login`, {
      method: "POST",
      headers: {
        Authorization: `Bearer ${github}`,
        "Content-Type": "application/json",
        ...(previous === undefined ? {} : { "X-Coor-Refresh": previous }),
      },
      body: JSON.stringify(body),
    });
    return { status: answer.status, body: await answer.json() };
  };
  const access = async (bearer, body) => {
    const answer = await mf.dispatchFetch(`${channel}/login/access`, {
      method: body === undefined ? "GET" : "POST",
      headers: {
        Authorization: `Bearer ${bearer}`,
        ...(body === undefined ? {} : { "Content-Type": "application/json" }),
      },
      ...(body === undefined ? {} : { body: typeof body === "string" ? body : JSON.stringify(body) }),
    });
    return { status: answer.status, body: await answer.json() };
  };
  return { mf, secret, repo, account, exchange, access, log: () => lines.join("") };
}

const approve = (login, extra = {}) => ({ action: "approve", login, role: "worker", agents: 1, days: 90, ...extra });

test("a read-only account requests access, and an admin approves, limits and revokes it", async (t) => {
  const { mf, secret, account, exchange, access, log } = await outsideBroker(t);
  const github = account("OutsideUser", 777);

  // The first sign-in records a pending request and issues no token.
  const first = await exchange(github, { agent: "w1" });
  assert.equal(first.status, 202);
  assert.deepEqual(first.body, { access: "pending", login: "OutsideUser", role: "worker", agent: "gh-777.w1" });
  assert.equal((await listTokens(mf, secret)).body.tokens.length, 0);
  // A second request while one is pending is refused.
  const second = await exchange(github, { agent: "w1" });
  assert.equal(second.status, 409);
  assert.equal(second.body.error.code, "access_pending");
  await waitForLog(log, /"what":"access_request"[^\n]*github:OutsideUser/, "the access_request audit line");

  // A channel-admin can list the requests, but cannot decide one.
  const channelAdmin = await issueToken(mf, secret, "admin-one", "channel-admin");
  const listed = await access(channelAdmin.token);
  assert.equal(listed.status, 200);
  assert.equal(listed.body.requests.length, 1);
  assert.equal(listed.body.requests[0].login, "OutsideUser");
  assert.equal(listed.body.requests[0].github_id, 777);
  assert.equal(listed.body.requests[0].state, "pending");
  assert.equal(listed.body.requests[0].agent, "gh-777.w1");
  assert.equal((await access(channelAdmin.token, approve("OutsideUser"))).status, 403);
  const worker = await issueToken(mf, secret, "worker-one", "worker");
  assert.equal((await access(worker.token)).status, 403);

  // Bad decisions are refused cleanly.
  for (const body of [
    "not json",
    { action: "approve", login: "OutsideUser" },
    approve("OutsideUser", { role: "admin" }),
    approve("OutsideUser", { role: "console" }),
    approve("OutsideUser", { agents: 0 }),
    approve("OutsideUser", { agents: 17 }),
    approve("OutsideUser", { days: 0 }),
    approve("OutsideUser", { days: 366 }),
    approve("OutsideUser", { days: 1.5 }),
    approve("-bad"),
    { action: "deny", login: "OutsideUser", role: "worker" },
    { action: "remove", login: "OutsideUser" },
  ])
    assert.equal((await access(secret, body)).status, 400, JSON.stringify(body));
  assert.equal((await access(secret, approve("NobodyHere"))).status, 404);
  assert.equal((await access(secret, { action: "revoke", login: "OutsideUser" })).status, 409);

  // The login does not depend on case.
  const approved = await access(secret, approve("outsideuser"));
  assert.equal(approved.status, 200);
  assert.equal(approved.body.state, "approved");
  assert.equal((await access(secret, approve("OutsideUser"))).status, 409);
  await waitForLog(log, /"what":"access_approve"[^\n]*worker, 1 agents, 90 days/, "the access_approve audit line");

  // After approval, the normal sign-in gives a worker token.
  const issued = await exchange(github, { agent: "w1" });
  assert.equal(issued.status, 201);
  assert.equal(issued.body.role, "worker");
  assert.equal(issued.body.agent, "gh-777.w1");
  assert.equal(Date.parse(issued.body.expires_at) - Date.parse(issued.body.issued_at), 30 * DAY);
  const sent = await send(mf, { kind: "msg", to: "all", body: "hello" }, { token: issued.body.token });
  assert.equal(sent.status, 201);
  // The approval allows one agent: a second agent name is refused, the same name is not.
  const other = await exchange(github, { agent: "w2" });
  assert.equal(other.status, 409);
  assert.equal(other.body.error.code, "access_limit");
  const reader = await exchange(github, { agent: "w1", role: "reader" });
  assert.equal(reader.status, 201);
  assert.equal(reader.body.role, "reader");
  // A console session still needs write access.
  assert.equal((await exchange(github, { role: "console" })).status, 403);
  // A refresh keeps the approved role.
  const refreshed = await exchange(github, {}, issued.body.token);
  assert.equal(refreshed.status, 201);
  assert.equal(refreshed.body.role, "worker");
  assert.equal(refreshed.body.agent, "gh-777.w1");

  // A revoke ends each token of the account and stops new tokens.
  const revoked = await access(secret, { action: "revoke", login: "OutsideUser" });
  assert.equal(revoked.status, 200);
  assert.equal(revoked.body.revoked_tokens, 3);
  for (const token of [issued.body.token, reader.body.token, refreshed.body.token])
    assert.equal((await send(mf, { kind: "msg", to: "all", body: "after" }, { token })).status, 401);
  const after = await exchange(github, { agent: "w1" });
  assert.equal(after.status, 403);
  assert.equal(after.body.error.code, "access_revoked");
  assert.equal((await exchange(github, {}, refreshed.body.token)).status, 401);
  // The admin's own tokens stay live.
  assert.equal((await access(channelAdmin.token)).status, 200);
  await waitForLog(log, /"what":"access_revoke"[^\n]*3 tokens revoked/, "the access_revoke audit line");

  // A new approval limits the role and the token life.
  const renewed = await access(secret, approve("OutsideUser", { role: "sender", agents: 2, days: 10 }));
  assert.equal(renewed.status, 200);
  const limited = await exchange(github, { agent: "w2", role: "worker" });
  assert.equal(limited.status, 201);
  assert.equal(limited.body.role, "sender");
  // The token ends with the approval, not after 30 days.
  assert.equal(limited.body.expires_at, renewed.body.expires_at);
  assert.ok(Date.parse(limited.body.expires_at) - Date.parse(limited.body.issued_at) <= 10 * DAY);
  assert.equal((await exchange(github, { agent: "w3" })).status, 201);
  assert.equal((await exchange(github, { agent: "w4" })).body.error.code, "access_limit");

  const text = log();
  assert.ok(![github, secret, issued.body.token].some((value) => text.includes(value)));
});

test("an admin denies a request; a denied account cannot request again; a collaborator needs no request", async (t) => {
  const { secret, repo, account, exchange, access } = await outsideBroker(t);
  const github = account("OtherUser", 888);
  assert.equal((await exchange(github, { role: "sender" })).status, 202);
  assert.equal((await access(secret)).body.requests[0].role, "sender");
  // A refresh never records a request.
  const stranger = account("Stranger", 999);
  const fake = `coor1.${randomBytes(8).toString("hex")}.${randomBytes(32).toString("base64url")}`;
  assert.notEqual((await exchange(stranger, {}, fake)).status, 202);
  assert.equal((await access(secret)).body.requests.length, 1);

  const denied = await access(secret, { action: "deny", login: "OtherUser" });
  assert.equal(denied.status, 200);
  assert.equal(denied.body.state, "denied");
  assert.equal((await access(secret, { action: "deny", login: "OtherUser" })).status, 409);
  const again = await exchange(github, {});
  assert.equal(again.status, 403);
  assert.equal(again.body.error.code, "access_denied");
  assert.equal((await access(secret)).body.requests[0].state, "denied");
  // An admin can still approve a denied account later.
  assert.equal((await access(secret, approve("OtherUser"))).status, 200);
  assert.equal((await exchange(github, {})).status, 201);

  // The collaborator rule does not change: push access gives a token with no request.
  repo.permissions = { pull: true, push: true, maintain: false, admin: false };
  const writer = account("Writer", 1000);
  const issued = await exchange(writer, {});
  assert.equal(issued.status, 201);
  assert.equal(issued.body.role, "worker");
  // A private repository with read access keeps the sender rule.
  repo.private = true;
  repo.permissions = { pull: true, push: false, maintain: false, admin: false };
  const privateReader = account("PrivateReader", 1001);
  assert.equal((await exchange(privateReader, {})).body.role, "sender");
  assert.equal((await access(secret)).body.requests.length, 1);
});

test("revoke and the agent limit see each agent name of the account, and only that account", async (t) => {
  const { mf, secret, account, exchange, access } = await outsideBroker(t);
  const github = account("OutsideUser", 777);
  const neighbour = account("Neighbour", 7770);
  for (const token of [github, neighbour]) assert.equal((await exchange(token, { agent: "w1" })).status, 202);
  assert.equal((await access(secret, approve("OutsideUser", { agents: 2 }))).status, 200);
  assert.equal((await access(secret, approve("Neighbour"))).status, 200);
  // An alias that starts with "console" is a normal agent name: it counts and it is revoked.
  const consolex = await exchange(github, { agent: "consolex" });
  assert.equal(consolex.status, 201);
  assert.equal(consolex.body.agent, "gh-777.consolex");
  assert.equal((await exchange(github, { agent: "w1" })).status, 201);
  assert.equal((await exchange(github, { agent: "consoley" })).body.error.code, "access_limit");
  const other = await exchange(neighbour, { agent: "w1" });
  assert.equal(other.status, 201);
  const revoked = await access(secret, { action: "revoke", login: "OutsideUser" });
  assert.equal(revoked.body.revoked_tokens, 2);
  assert.equal((await send(mf, { kind: "msg", to: "all", body: "x" }, { token: consolex.body.token })).status, 401);
  // gh-7770 is a different account: its token stays live.
  assert.equal((await send(mf, { kind: "msg", to: "all", body: "x" }, { token: other.body.token })).status, 201);
});

test("a login keeps one row: a rename deletes the stale row of the old owner, and a live approval conflicts", async (t) => {
  const { secret, account, exchange, access } = await outsideBroker(t);
  const stale = account("Taken", 30);
  assert.equal((await exchange(stale, {})).status, 202);
  const alice = account("Alice", 31);
  assert.equal((await exchange(alice, {})).status, 202);
  assert.equal((await access(secret, approve("Alice"))).status, 200);
  // Alice renames to the login of the stale pending row and signs in.
  const renamed = account("Taken", 31);
  assert.equal((await exchange(renamed, {})).status, 201);
  const rows = (await access(secret)).body.requests;
  assert.deepEqual(
    rows.map((row) => [row.login, row.github_id, row.state]),
    [["Taken", 31, "approved"]],
  );
  // The admin can still act on the login.
  assert.equal((await access(secret, { action: "revoke", login: "Taken" })).status, 200);
  assert.equal((await access(secret, approve("Taken"))).status, 200);
  // A new account with the login of a live approval is refused.
  const thief = account("Taken", 32);
  const refused = await exchange(thief, {});
  assert.equal(refused.status, 409);
  assert.equal(refused.body.error.code, "access_conflict");
  assert.equal((await access(secret)).body.requests.length, 1);
});
