// Admin console access and durable inbox tests, from GitHub OAuth REST docs and docs/protocol.md; local Miniflare only.

import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { test } from "node:test";
import { Response } from "miniflare";
import { BASE, openStream, replay, send, startBroker } from "./support/broker.mjs";
import { issueToken, listTokens, newAdminSecret, revoke, tokenCall } from "./support/tokens.mjs";
import { waitFor, waitForLog } from "./support/wait.mjs";

const channel = BASE.replace("http:", "https:");
const random = () => randomBytes(32).toString("hex");

async function setup(t) {
  const secret = newAdminSecret();
  const appSecret = random();
  const githubToken = `gho_${random()}`;
  const lines = [];
  let permissions = { pull: true, push: true, admin: true, maintain: true };
  const mf = await startBroker({
    devAuth: false,
    bindings: {
      COOR_ADMIN_SECRET: secret,
      COOR_GITHUB_CLIENT_ID: "testclient",
      COOR_GITHUB_CLIENT_SECRET: appSecret,
    },
    stdio: (out, err) => {
      for (const stream of [out, err]) stream.on("data", (chunk) => lines.push(String(chunk)));
    },
    outboundService: async (req) => {
      const url = new URL(req.url);
      assert.equal(url.origin, "https://api.github.com");
      if (url.pathname === "/applications/testclient/token") {
        const body = await req.json();
        if (body.access_token !== githubToken) return new Response(null, { status: 404 });
        return Response.json({ user: { login: "ExampleUser", id: 123 } });
      }
      assert.equal(url.pathname, "/repos/neotech/camcraft");
      assert.ok(req.headers.get("Authorization") === `Bearer ${githubToken}`);
      return Response.json({ full_name: "NeoTech/Camcraft", private: false, permissions });
    },
  });
  t.after(() => mf.dispose());
  const call = (path, token, body) =>
    mf.dispatchFetch(`${channel}/${path}`, {
      method: body === undefined ? "GET" : "POST",
      headers: {
        ...(token === undefined ? {} : { Authorization: `Bearer ${token}` }),
        ...(body === undefined ? {} : { "Content-Type": "application/json" }),
      },
      ...(body === undefined ? {} : { body: JSON.stringify(body) }),
    });
  const enabled = await mf.dispatchFetch(`${channel}/login/config`, {
    method: "PUT",
    headers: { Authorization: `Bearer ${secret}`, "Content-Type": "application/json" },
    body: '{"login":"on"}',
  });
  assert.equal(enabled.status, 200);
  const login = (body = { role: "console" }, previous) =>
    mf.dispatchFetch(`${channel}/login`, {
      method: "POST",
      headers: {
        Authorization: `Bearer ${githubToken}`,
        "Content-Type": "application/json",
        ...(previous === undefined ? {} : { "X-Coor-Refresh": previous }),
      },
      body: JSON.stringify(body),
    });
  return {
    mf,
    secret,
    appSecret,
    githubToken,
    lines,
    call,
    login,
    permission: (value) => {
      permissions = value;
    },
  };
}

async function consoleLogin(login) {
  const answer = await login();
  assert.equal(answer.status, 201);
  assert.equal(answer.headers.get("Cache-Control"), "no-store");
  const session = await answer.json();
  assert.equal(session.role, "console");
  // No fixed 15-minute life (#154): the token row shows the 30-day idle limit.
  assert.equal(Date.parse(session.expires_at) - Date.parse(session.issued_at), 30 * 86_400_000);
  return session;
}

test("console login requires admin or maintain and refresh checks access again", async (t) => {
  const { login, permission, call, mf, secret } = await setup(t);
  permission({ pull: true, push: true, maintain: false, admin: false });
  assert.equal((await login()).status, 403);
  permission({ pull: true, push: true, maintain: true, admin: false });
  const session = await consoleLogin(login);
  permission({ pull: true, push: true, maintain: false, admin: true });
  const refreshed = await login({}, session.token);
  assert.equal(refreshed.status, 201);
  const newSession = await refreshed.json();
  assert.equal(newSession.role, "console");
  assert.equal(newSession.agent, session.agent);
  permission({ pull: true, push: true, maintain: false, admin: false });
  assert.equal((await login({}, newSession.token)).status, 403);
  // Loss of permission prevents a refresh. Explicit revocation stops access now.
  const removed = await revoke(mf, secret, { token_id: newSession.token_id });
  assert.equal(removed.status, 200);
  assert.equal((await call("console?after=0", newSession.token)).status, 401);
  assert.equal((await login({}, newSession.token)).status, 401);
});

test("only an OAuth console session can read the console and it cannot take agent or admin actions", async (t) => {
  const { mf, secret, call, login } = await setup(t);
  const session = await consoleLogin(login);
  const worker = await issueToken(mf, secret, "worker-one", "worker");
  const admin = await issueToken(mf, secret, "admin-one", "admin");
  for (const token of [worker.token, admin.token]) {
    assert.equal((await call("console?after=0", token)).status, 403);
  }
  assert.equal((await call("console?after=0", secret)).status, 401);
  assert.equal((await call("console?after=0")).status, 401);
  for (const [path, body] of [
    ["leases", { key: "issue:101", kind: "work", modules: [] }],
    ["heartbeat", {}],
    ["tokens", { agent: "created", role: "reader" }],
    ["queue", { op: "enqueue", kind: "review", pr: 101, head: "a".repeat(40), base: "main", host: "console-test" }],
  ]) {
    const answer = await call(path, session.token, body);
    assert.ok(answer.status >= 400 && answer.status < 500, `${path} must refuse a console token`);
  }
  const stream = await mf.dispatchFetch(`${channel}/stream`, {
    headers: { Authorization: `Bearer ${session.token}`, Upgrade: "websocket" },
  });
  assert.equal(stream.status, 403, "console sessions use the scoped console feed");
  const manual = await tokenCall(mf, secret, { body: { agent: "manual-console", role: "console" } });
  assert.equal(manual.status, 400);
  for (const query of ["after=-1", "after=no", "after=0&unknown=true", "after=0&after=1"]) {
    assert.equal((await call(`console?${query}`, session.token)).status, 400);
  }
});

test("console messages have a broker operator mark and unread messages survive an offline agent", async (t) => {
  const { mf, secret, call, login, lines, appSecret, githubToken } = await setup(t);
  const session = await consoleLogin(login);
  const worker = await issueToken(mf, secret, "offline-worker", "worker");
  const other = await issueToken(mf, secret, "other-worker", "worker");
  const sent = [];
  for (const [to, body] of [
    ["offline-worker", "direct message"],
    ["all", "fleet message"],
    ["group:worker", "group message"],
    ["other-worker", "different inbox"],
  ]) {
    const answer = await send(mf, { to, kind: "msg", body }, { token: session.token });
    assert.equal(answer.status, 201);
    const message = await answer.json();
    assert.deepEqual(message.operator, { github_id: 123, login: "ExampleUser" });
    sent.push(message);
  }
  const spoof = await send(
    mf,
    { to: "all", kind: "msg", body: "spoof", operator: { github_id: 123, login: "ExampleUser" } },
    { token: worker.token },
  );
  assert.equal(spoof.status, 400);
  const pasted = await send(mf, { to: "all", kind: "msg", body: githubToken }, { token: session.token });
  assert.equal(pasted.status, 400);
  const pastedText = await pasted.text();
  assert.ok(!pastedText.includes(githubToken), "a secret refusal must not repeat its input");
  const history = await replay(mf, "?after=0", { token: worker.token });
  assert.equal(history.status, 200);
  assert.equal(history.body.inbox_after, sent[0].seq - 1);
  assert.deepEqual(history.body.messages.find((message) => message.seq === sent[0].seq)?.operator, {
    github_id: 123,
    login: "ExampleUser",
  });
  const unread = await call("inbox?group=worker", worker.token);
  assert.equal(unread.status, 200);
  const first = await unread.json();
  assert.deepEqual(
    first.messages.map((message) => message.seq),
    sent.slice(0, 3).map((message) => message.seq),
  );
  assert.equal(first.read_through, 0);
  assert.ok(first.delivered_through >= sent[2].seq);
  // A repeated read before acknowledgment must return the same messages.
  const again = await (await call("inbox?group=worker", worker.token)).json();
  assert.deepEqual(
    again.messages.map((message) => message.seq),
    first.messages.map((message) => message.seq),
  );
  assert.equal((await call("inbox", worker.token, { through: first.through + 1 })).status, 400);
  const acknowledged = await call("inbox", worker.token, { through: first.through });
  assert.equal(acknowledged.status, 200);
  const empty = await (await call("inbox?group=worker", worker.token)).json();
  assert.deepEqual(empty.messages, []);
  assert.equal(empty.read_through, first.through);
  const separate = await (await call("inbox", other.token)).json();
  assert.ok(separate.messages.some((message) => message.seq === sent[3].seq));
  assert.ok(!separate.messages.some((message) => message.seq === sent[0].seq));
  const snapshot = await call("console?after=0", session.token);
  assert.equal(snapshot.status, 200);
  assert.equal(snapshot.headers.get("Cache-Control"), "no-store");
  const fleet = await snapshot.json();
  assert.deepEqual(fleet.agents.find((entry) => entry.agent_id === "offline-worker")?.groups, ["worker"]);
  assert.ok(fleet.messages.some((message) => message.seq === sent[0].seq));
  for (const key of ["first_seq", "last_seq", "agents", "leases", "queue", "metrics", "broker"]) {
    assert.ok(Object.hasOwn(fleet, key), `console response needs ${key}`);
  }
  const agent = fleet.agents.find((entry) => entry.agent_id === "offline-worker");
  assert.ok(agent);
  assert.equal(agent.unread, 0);
  assert.equal(agent.read_through, first.through);
  assert.ok(agent.delivered_through >= first.through);
  const audit = await (await call("audit", session.token)).json();
  assert.ok(audit.entries.some((entry) => entry.what === "console_login"));
  assert.equal(audit.entries.filter((entry) => entry.what === "console_message").length, 4);
  const observable = JSON.stringify({ fleet, audit, lines: lines.join("") });
  for (const value of [session.token, worker.token, other.token, secret, appSecret, githubToken]) {
    assert.ok(!observable.includes(value), "credentials must not enter the feed or audit log");
  }
});

test("the console sees agent connections and disconnects", async (t) => {
  const { mf, secret, call, login } = await setup(t);
  const session = await consoleLogin(login);
  const worker = await issueToken(mf, secret, "visible-worker", "worker");
  const stream = await openStream(mf, { token: worker.token, subscribe: 0 });
  t.after(() => {
    if (stream.closeCode() === null) stream.close();
  });
  const live = await (await call("console?after=0", session.token)).json();
  const agent = live.agents.find((entry) => entry.agent_id === "visible-worker");
  assert.ok(agent);
  assert.ok(agent.streams > 0);
  assert.ok(live.metrics.gauges.open_streams > 0);
  assert.ok(live.activity.some((event) => event.agent === "visible-worker" && event.event === "connect"));
  stream.close();
  // The close callback runs asynchronously in workerd. Wait for it with a deadline (issue #219).
  const offline = await waitFor(async () => {
    const snapshot = await (await call("console?after=0", session.token)).json();
    const entry = snapshot.agents.find((item) => item.agent_id === "visible-worker");
    return entry?.streams === 0 ? entry : null;
  }, "visible-worker has no open stream");
  assert.equal(offline.streams, 0);
});

test("fleet broadcasts have one channel rate limit and retries return the stored message", async (t) => {
  const { mf, call, login } = await setup(t);
  const session = await consoleLogin(login);
  const sent = [];
  for (let i = 0; i < 6; i++) {
    const result = await send(
      mf,
      { to: "all", kind: "msg", body: `fleet update ${i}`, nonce: `broadcast-retry-${i}` },
      { token: session.token },
    );
    assert.equal(result.status, 201);
    sent.push(await result.json());
  }
  const retry = await send(
    mf,
    { to: "all", kind: "msg", body: "fleet update 5", nonce: "broadcast-retry-5" },
    { token: session.token },
  );
  assert.equal(retry.status, 200);
  assert.equal((await retry.json()).seq, sent[5].seq);
  const secondLogin = await login({ role: "console", agent: "second-console" });
  assert.equal(secondLogin.status, 201);
  const otherSession = await secondLogin.json();
  const refused = await send(
    mf,
    { to: "all", kind: "msg", body: "too many broadcasts" },
    { token: otherSession.token },
  );
  assert.equal(refused.status, 429);
  assert.ok(Number(refused.headers.get("Retry-After")) > 0);
  const snapshot = await (await call("console?after=0", session.token)).json();
  assert.equal(snapshot.messages.filter((message) => message.to === "all").length, 6);
});

test("console identity is separate from the same GitHub account's agent inbox", async (t) => {
  const { mf, call, login } = await setup(t);
  const agentLogin = await login({});
  assert.equal(agentLogin.status, 201);
  const agent = await agentLogin.json();
  assert.equal(agent.agent, "gh-123");
  const session = await consoleLogin(login);
  assert.equal(session.agent, "gh-123.console");
  assert.notEqual(session.agent, agent.agent);
  const sent = [];
  for (const to of [agent.agent, "all"]) {
    const answer = await send(mf, { to, kind: "msg", body: "operator update" }, { token: session.token });
    assert.equal(answer.status, 201);
    const message = await answer.json();
    assert.equal(message.from, session.agent);
    sent.push(message.seq);
  }
  const inbox = await call("inbox", agent.token);
  assert.equal(inbox.status, 200);
  assert.deepEqual(
    (await inbox.json()).messages.map((message) => message.seq),
    sent,
  );
  for (const alias of ["console", "console.admin", "console."]) {
    assert.equal((await login({ agent: alias, role: "worker" })).status, 400);
  }
  assert.equal((await login({ agent: "console-helper", role: "worker" })).status, 201);
  assert.equal((await login({ agent: "a".repeat(33), role: "console" })).status, 400);
  const named = await login({ agent: "a".repeat(32), role: "console" });
  assert.equal(named.status, 201);
  const namedSession = await named.json();
  assert.equal(namedSession.agent, `gh-123.console.${"a".repeat(32)}`);
  const refreshed = await login({}, namedSession.token);
  assert.equal(refreshed.status, 201);
  const replacement = await refreshed.json();
  assert.equal(replacement.role, "console");
  assert.equal(replacement.agent, namedSession.agent);
});

test("GitHub console sessions cannot send operator commands", async (t) => {
  const { call, login } = await setup(t);
  const session = await consoleLogin(login);
  const response = await call("messages", session.token, {
    kind: "command",
    command: { cmd: "status", args: [] },
    body: "status",
    nonce: "console-command-refused",
  });
  assert.equal(response.status, 403);
  const feed = await (await call("console?after=0", session.token)).json();
  assert.equal(feed.messages.length, 0);
});

test("an admin lists console sessions and revokes each session of one GitHub login (#154)", async (t) => {
  const { mf, secret, call, login, lines, githubToken } = await setup(t);
  const first = await consoleLogin(login);
  const second = await (await login({ role: "console", agent: "laptop" })).json();
  assert.equal((await call("console?after=0", first.token)).status, 200);
  const listed = (await listTokens(mf, secret)).body.tokens.filter((token) => token.console !== undefined);
  assert.equal(listed.length, 2);
  for (const token of listed) {
    assert.equal(token.console.login, "ExampleUser");
    assert.equal(token.console.github_id, 123);
    assert.equal(token.console.idle_limit_days, 30);
    assert.ok(Date.parse(token.console.created_at) > 0 && Date.parse(token.console.last_used_at) > 0);
  }
  const answer = await revoke(mf, secret, { console_login: "exampleuser", reason: "rotation test" });
  assert.equal(answer.status, 200);
  assert.deepEqual(answer.body.revoked.sort(), [first.token_id, second.token_id].sort());
  for (const session of [first, second]) {
    const ended = await call("console?after=0", session.token);
    assert.equal(ended.status, 401);
    assert.equal((await ended.json()).error.message, "session ended: revoked by admin secret: rotation test");
  }
  // Wait for the audit line of the revocation, the last line that the steps above
  // write, not a fixed time (issue #223).
  const text = await waitForLog(() => lines.join(""), '"why":"rotation test"', "the revocation audit line");
  for (const value of [first.token, second.token, githubToken]) assert.ok(!text.includes(value), "no token in a log");
});
