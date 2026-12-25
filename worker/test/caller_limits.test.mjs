// Limits for each caller in workerd through Miniflare: the sign-in, the storage of a channel and the calls that write (docs/protocol.md, section 13). No Cloudflare account is used.

import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { mkdtemp, readdir, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { test } from "node:test";
import { Response } from "miniflare";
import { heartbeat, listLeases, release, replay, send, startBroker, take } from "./support/broker.mjs";
import { fakeToken, issueToken, newAdminSecret, startTokenBroker } from "./support/tokens.mjs";

const random = () => randomBytes(24).toString("hex");
const HTTPS = "https://localhost/v1/channels/NeoTech";

/**
 * A broker with GitHub sign-in on for one channel. `accounts` maps a GitHub token to an account id.
 * `github` counts the token checks; it can set the answer time, the accounts with no access and an outage.
 */
async function signInBroker(t, options = {}) {
  const secret = newAdminSecret();
  const accounts = new Map();
  const github = { checks: 0, delay: 0, noAccess: new Set(), down: false };
  const mf = await startBroker({
    devAuth: false,
    bindings: {
      COOR_ADMIN_SECRET: secret,
      COOR_GITHUB_CLIENT_ID: "testclient",
      COOR_GITHUB_CLIENT_SECRET: random(),
    },
    outboundService: async (request) => {
      if (!new URL(request.url).pathname.startsWith("/applications/")) {
        const token = request.headers.get("Authorization").replace("Bearer ", "");
        if (github.noAccess.has(accounts.get(token))) return new Response(null, { status: 404 });
        return Response.json({ full_name: "neotech/one", private: false, permissions: { pull: true, push: true } });
      }
      github.checks++;
      await new Promise((done) => setTimeout(done, github.delay));
      if (github.down) return new Response(null, { status: 503 });
      const id = accounts.get((await request.json()).access_token);
      return id === undefined
        ? new Response(null, { status: 404 })
        : Response.json({ user: { login: `user-${id}`, id } });
    },
    ...options,
  });
  // A test can stop the broker itself to read the files.
  t.after(() => mf.dispose().catch(() => undefined));
  const base = `${HTTPS}/one`;
  const config = await mf.dispatchFetch(`${base}/login/config`, {
    method: "PUT",
    headers: { Authorization: `Bearer ${secret}`, "Content-Type": "application/json" },
    body: '{"login":"on"}',
  });
  assert.equal(config.status, 200);
  const account = (id) => {
    const token = `gho_${random()}`;
    accounts.set(token, id);
    return token;
  };
  const login = async (token, address, { agent, previous } = {}) => {
    const answer = await mf.dispatchFetch(`${base}/login`, {
      method: "POST",
      headers: {
        Authorization: `Bearer ${token}`,
        "Content-Type": "application/json",
        "CF-Connecting-IP": address,
        ...(previous === undefined ? {} : { "X-Coor-Refresh": previous }),
      },
      body: JSON.stringify(agent === undefined ? {} : { agent }),
    });
    return { status: answer.status, retryAfter: Number(answer.headers.get("Retry-After")), body: await answer.json() };
  };
  return { mf, secret, account, login, github };
}

test("a sign-in that GitHub refuses counts for its address only", async (t) => {
  const { account, login } = await signInBroker(t);
  const person = account(1);
  const first = await login(person, "192.0.2.1", { agent: "one" });
  assert.equal(first.status, 201);
  for (let i = 0; i < 20; i++) assert.equal((await login(`gho_${random()}`, "192.0.2.9")).status, 401);
  const limited = await login(`gho_${random()}`, "192.0.2.9");
  assert.equal(limited.status, 429);
  assert.equal(limited.body.error.code, "rate_limited");
  assert.ok(limited.retryAfter > 0);
  assert.equal((await login(person, "192.0.2.1", { agent: "two" })).status, 201);
  assert.equal((await login(person, "192.0.2.1", { previous: first.body.token })).status, 201);
});

test("the sign-in limit is for one GitHub account, not for the channel", async (t) => {
  const { account, login } = await signInBroker(t);
  const busy = account(1);
  const answers = [];
  for (let i = 0; i < 21; i++) answers.push(await login(busy, "192.0.2.1", { agent: `agent-${i}` }));
  assert.deepEqual(
    answers.map((answer) => answer.status),
    [...Array(20).fill(201), 429],
  );
  assert.ok(answers.at(-1).retryAfter > 0);
  assert.equal((await login(account(2), "192.0.2.1")).status, 201);
});

test("the GitHub checks of an account with no access count for the account at each address", async (t) => {
  const { account, login, github } = await signInBroker(t);
  github.noAccess.add(1);
  const token = account(1);
  const answers = [];
  for (const address of ["192.0.2.1", "192.0.2.2"])
    for (let i = 0; i < 25; i++) answers.push((await login(token, address)).status);
  assert.equal(github.checks, 20);
  assert.deepEqual([answers[0], answers[19], answers[20], answers.at(-1)], [403, 403, 429, 429]);
  // The addresses stay open for a different account.
  assert.equal((await login(account(2), "192.0.2.1")).status, 201);
  assert.equal((await login(account(2), "192.0.2.2")).status, 201);
});

test("logins in progress count before the call to GitHub", async (t) => {
  const { account, login, github } = await signInBroker(t);
  github.delay = 300;
  const answers = await Promise.all(Array.from({ length: 60 }, () => login(`gho_${random()}`, "192.0.2.9")));
  assert.equal(github.checks, 20);
  assert.equal(answers.filter((answer) => answer.status === 429).length, 40);
  assert.equal((await login(account(1), "192.0.2.1")).status, 201);
});

test("logins without an answer of GitHub have a limit, and good logins give their place back", async (t) => {
  const { account, login, github } = await signInBroker(t);
  // The first login of each agent of a fleet of 60 at one address, each with its own account.
  for (let i = 1; i <= 60; i++) assert.equal((await login(account(i), "192.0.2.1")).status, 201);
  assert.equal(github.checks, 60);
  github.checks = 0;
  github.down = true;
  const answers = [];
  for (let i = 0; i < 25; i++) answers.push(await login(`gho_${random()}`, "192.0.2.1"));
  assert.equal(github.checks, 20);
  assert.deepEqual([answers[19].status, answers[20].status], [502, 429]);
  assert.ok(answers[20].retryAfter <= 60);
});

test("a refresh with a live token counts for its account, not for its address", async (t) => {
  const { account, login, github } = await signInBroker(t);
  const first = await login(account(1), "192.0.2.1", { agent: "one" });
  for (let i = 0; i < 20; i++) await login(`gho_${random()}`, "192.0.2.9");
  assert.equal((await login(account(1), "192.0.2.9")).status, 429);
  const previous = first.body.token;
  assert.equal((await login(account(1), "192.0.2.9", { previous })).status, 201);
  github.checks = 0;
  for (let i = 0; i < 25; i++) await login(`gho_${random()}`, `192.0.2.${i + 20}`, { previous });
  assert.ok(github.checks <= 20, `${github.checks} checks`);
});

/** The tables of each stored object. A file with no table is an object that stored nothing. */
async function storedObjects(directory) {
  const files = (await readdir(directory, { recursive: true })).filter(
    (name) => name.endsWith(".sqlite") && !name.endsWith("metadata.sqlite"),
  );
  return files
    .map((name) => {
      const db = new DatabaseSync(join(directory, name), { readOnly: true });
      const tables = db.prepare("SELECT name FROM sqlite_master WHERE type = 'table'").all();
      db.close();
      return tables.map((row) => row.name);
    })
    .filter((tables) => tables.length > 0);
}

test("only a verified sign-in makes the storage of a channel", async (t) => {
  const persist = await mkdtemp(join(tmpdir(), "coor-storage-"));
  const { mf, secret } = await signInBroker(t, { persist });
  t.after(() => rm(persist, { recursive: true, force: true }));
  // The storage of the channel "one", of the metrics object and of the channel directory.
  await (await mf.dispatchFetch("http://localhost/metrics")).text();
  const ask = async (path, init = {}, bearer = fakeToken()) => {
    const answer = await mf.dispatchFetch(`${HTTPS}/${path}`, {
      ...init,
      headers: { Authorization: `Bearer ${bearer}`, "Content-Type": "application/json", ...init.headers },
    });
    await answer.text();
    return answer.status;
  };
  assert.equal(await ask("none-1/messages"), 401);
  assert.equal(await ask("none-2/messages", { method: "POST", body: '{"body":"x","nonce":"nonce-0001"}' }), 401);
  assert.equal(await ask("none-3/messages", { method: "POST", body: "no JSON" }), 400);
  assert.equal(await ask("none-4/leases", { method: "POST", body: JSON.stringify({ key: fakeToken() }) }), 400);
  assert.equal(await ask("none-5/queue", { method: "POST", body: '{"op":"list","kind":"merge"}' }), 401);
  assert.equal(await ask("none-6/stream", { headers: { Upgrade: "websocket" } }), 401);
  assert.equal(await ask("none-7/login", { method: "GET" }), 403);
  assert.equal(await ask("none-8/login", { method: "POST", body: "{}" }, `gho_${random()}`), 403);
  assert.equal(await ask("none-9/health"), 401);
  assert.equal(await ask("none-10/console/renew", { method: "POST" }), 401);
  assert.equal(await ask("none-11/tokens", {}, random()), 401);
  // A first sign-in with the admin secret makes the channel, also after such a request.
  const base = "http://localhost/v1/channels/NeoTech/none-1";
  const worker = await issueToken(mf, secret, "worker", "worker", {}, { base });
  assert.equal((await send(mf, { body: "one" }, { token: worker.token, base })).status, 201);
  await mf.dispose();
  const stored = await storedObjects(persist);
  assert.equal(stored.filter((tables) => tables.includes("tokens")).length, 2, "the channels one and none-1");
});

test("a channel of an older version that is not in the channel directory keeps its tokens", async (t) => {
  const persist = await mkdtemp(join(tmpdir(), "coor-storage-"));
  t.after(() => rm(persist, { recursive: true, force: true }));
  const base = "http://localhost/v1/channels/NeoTech/old";
  const first = await startTokenBroker({ persist });
  const { token } = await issueToken(first.mf, first.secret, "worker", "worker", {}, { base });
  await first.mf.dispose();
  for (const name of await readdir(persist, { recursive: true })) {
    if (!name.endsWith(".sqlite") || name.endsWith("metadata.sqlite")) continue;
    const db = new DatabaseSync(join(persist, name));
    if (db.prepare("SELECT 1 FROM sqlite_master WHERE name = 'known_channels'").get())
      db.exec("DELETE FROM known_channels");
    db.close();
  }
  const second = await startTokenBroker({ persist, secret: first.secret });
  t.after(() => second.mf.dispose());
  assert.equal((await send(second.mf, { body: "one" }, { token, base })).status, 201);
});

test("each call that writes counts for the token, and a release always works", async (t) => {
  const { mf, secret } = await startTokenBroker();
  t.after(() => mf.dispose());
  const base = "http://localhost/v1/channels/NeoTech/writes";
  const options = { limits: { messages_per_minute: 10 } };
  const busy = await issueToken(mf, secret, "busy", "worker", options, { base });
  const other = await issueToken(mf, secret, "other", "worker", {}, { base });
  const call = { token: busy.token, base };
  let accepted = 0;
  let last;
  for (let i = 0; i < 200; i++) {
    last = await take(mf, undefined, { key: "issue:1", kind: "work" }, call);
    if (last.status !== 201) break;
    accepted++;
    assert.equal((await release(mf, undefined, "issue:1", call)).status, 200);
  }
  // 240 calls and the message limit of the token: 125 takes and 125 releases.
  assert.equal(accepted, 125);
  assert.deepEqual([last.status, last.body.error.code], [429, "rate_limited"]);
  const refused = await send(mf, { body: "x" }, call);
  assert.equal(refused.status, 429);
  assert.ok(Number(refused.headers.get("Retry-After")) > 0);
  await refused.text();
  assert.equal((await heartbeat(mf, undefined, call)).status, 429);
  const queue = (body) =>
    mf.dispatchFetch(`${base}/queue`, {
      method: "POST",
      headers: { Authorization: `Bearer ${busy.token}`, "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
  assert.equal((await queue({ op: "next", kind: "merge" })).status, 429);
  // A read does not count, and a different token has its own limit.
  assert.equal((await queue({ op: "list", kind: "merge" })).status, 200);
  assert.equal((await listLeases(mf, undefined, call)).status, 200);
  assert.equal((await replay(mf, "", call)).status, 200);
  assert.equal((await release(mf, undefined, "issue:1", call)).status, 404);
  assert.equal((await take(mf, undefined, { key: "issue:1", kind: "work" }, { token: other.token, base })).status, 201);
  const revoked = await mf.dispatchFetch(`${base}/identity/revoke`, {
    method: "POST",
    headers: { Authorization: `Bearer ${busy.token}` },
  });
  assert.equal(revoked.status, 200);
});

test("a caller at its limit can still stop work and remove access", async (t) => {
  const { mf, secret } = await startTokenBroker();
  t.after(() => mf.dispose());
  const base = "http://localhost/v1/channels/NeoTech/stops";
  const admin = await issueToken(mf, secret, "boss", "admin", {}, { base });
  const bridge = await issueToken(mf, secret, "bridge", "bridge", {}, { base });
  const call = async (token, path, body, method = "POST") => {
    const answer = await mf.dispatchFetch(`${base}/${path}`, {
      method,
      headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
    const text = await answer.text();
    return [answer.status, text];
  };
  const code = async (...args) => (await call(...args))[0];
  assert.equal(await code(admin.token, "login/config", { login: "on" }, "PUT"), 200);
  assert.equal(await code(admin.token, "login/console", { login: "person", allow: true }), 200);
  const lease = { key: "issue:7", holder: "github:person" };
  const [taken, text] = await call(bridge.token, "bridge/leases", { op: "take", ...lease });
  assert.equal(taken, 201, text);
  // Each token uses its limit with a call that writes.
  let last = 0;
  for (let i = 0; i < 700 && last !== 429; i++)
    last = await code(admin.token, "status", { state: "session", text: `step ${i}` });
  assert.equal(last, 429);
  last = 0;
  for (let i = 0; i < 700 && last !== 429; i++) last = await code(bridge.token, "bridge/leases", { op: "take", ...lease });
  assert.equal(last, 429);

  assert.equal(await code(bridge.token, "bridge/leases", { op: "release", ...lease, reason: "closed" }), 200);
  const hold = (on, reason) => code(admin.token, "queue", { op: "hold", kind: "merge", hold: on, reason });
  assert.equal(await hold(true, "stop the merges"), 200);
  assert.equal(await hold(true, "one more reason"), 429);
  assert.equal(await hold(false, "go on"), 429);
  const stop = { op: "train_stop", kind: "merge", base: "main", train: 1, reason: "stop" };
  assert.equal((await call(admin.token, "queue", stop))[1].includes("rate_limited"), false);
  assert.equal(await code(admin.token, "login/config", { login: "off" }, "PUT"), 200);
  assert.equal(await code(admin.token, "login/config", { login: "on" }, "PUT"), 429);
  assert.equal(await code(admin.token, "login/console", { login: "person", allow: false }), 200);
  assert.equal(await code(admin.token, "login/console", { login: "person", allow: true }), 429);
  // No account asked for access and no runner host is there, so the broker reads the call and finds nothing.
  assert.equal(await code(admin.token, "login/access", { action: "revoke", login: "person" }), 404);
  assert.equal(await code(admin.token, "runners", { op: "revoke", host: "builder", reason: "stop" }), 404);
});

test("a busy minute of 60 agents on one channel stays far below each limit", async (t) => {
  const { mf, secret } = await startTokenBroker();
  t.after(() => mf.dispose());
  const base = "http://localhost/v1/channels/NeoTech/fleet";
  const status = (token, body) =>
    mf.dispatchFetch(`${base}/status`, {
      method: "POST",
      headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
  let most = 0;
  await Promise.all(
    Array.from({ length: 60 }, async (_, index) => {
      const { token } = await issueToken(mf, secret, `agent-${index}`, "worker", {}, { base });
      const call = { token, base };
      let writes = 0;
      const ok = async (answer) => {
        writes++;
        const { status: code } = await answer;
        assert.ok(code < 300, `HTTP ${code}`);
      };
      // More than one agent does in one minute: two issues with their messages, states and heartbeats.
      for (const key of [`issue:${index * 2 + 1}`, `issue:${index * 2 + 2}`]) {
        await ok(take(mf, undefined, { key, kind: "work" }, call));
        for (let i = 0; i < 5; i++) await ok(send(mf, { body: `state ${i}` }, call));
        for (let i = 0; i < 5; i++) await ok(status(token, { state: "session", text: `step ${i}` }));
        for (let i = 0; i < 5; i++) await ok(heartbeat(mf, undefined, call));
        await ok(release(mf, undefined, key, call));
      }
      most = Math.max(most, writes);
    }),
  );
  assert.ok(most * 4 < 300, `${most} calls of one token`);
});
