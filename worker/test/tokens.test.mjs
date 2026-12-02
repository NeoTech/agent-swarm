// Local tests of the tokens of NeoTech/agent-swarm#6 in workerd through Miniflare: roles, the admin secret, the sender from the token and revocation. Each secret and each token is made in the test run. No Cloudflare account is used.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { heartbeat, listLeases, openStream, release, replay, send, take } from "./support/broker.mjs";
import {
  fakeToken,
  issueToken,
  listTokens,
  newAdminSecret,
  revoke,
  startTokenBroker,
  tokenCall,
} from "./support/tokens.mjs";
import { waitForLog } from "./support/wait.mjs";

let broker;
let mf;
let secret;
before(async () => {
  broker = await startTokenBroker();
  ({ mf, secret } = broker);
});
after(async () => {
  await mf?.dispose();
});

const channel = (name) => `http://localhost/v1/channels/NeoTech/${name}`;
const code = async (resPromise) => {
  const res = await resPromise;
  const body = await res.json();
  return [res.status, body.error?.code ?? null];
};

test("each role can do only its routes", async () => {
  const base = channel("roles");
  const expected = {
    //            replay, stream, send, lease list, lease take, heartbeat, token list, token issue, token revoke
    reader: [200, 101, 403, 200, 403, 403, 403, 403, 403],
    sender: [200, 101, 201, 200, 403, 403, 403, 403, 403],
    worker: [200, 101, 201, 200, 201, 200, 403, 403, 403],
    coordinator: [200, 101, 201, 200, 201, 200, 403, 403, 403],
    admin: [200, 101, 201, 200, 201, 200, 200, 201, 200],
  };
  let issue = 100;
  for (const [role, want] of Object.entries(expected)) {
    const { token } = await issueToken(mf, secret, `agent-${role}`, role, {}, { base });
    const got = [];
    got.push((await replay(mf, "", { token, base })).status);
    const stream = await mf.dispatchFetch(`${base}/stream`, {
      headers: { Authorization: `Bearer ${token}`, Upgrade: "websocket" },
    });
    got.push(stream.status);
    stream.webSocket?.accept();
    stream.webSocket?.close(1000, "done");
    const sent = await send(mf, { body: `from ${role}` }, { token, base });
    got.push(sent.status);
    if (sent.status === 403) assert.equal((await sent.json()).error.code, "forbidden");
    got.push((await listLeases(mf, undefined, { token, base })).status);
    const taken = await take(mf, undefined, { key: `issue:${++issue}`, kind: "work" }, { token, base });
    got.push(taken.status);
    if (taken.status === 201) assert.equal(taken.body.holder, `agent-${role}`, "the holder is the agent of the token");
    else assert.equal(taken.body.error.code, "forbidden");
    got.push((await heartbeat(mf, undefined, { token, base })).status);
    got.push((await listTokens(mf, token, { base })).status);
    got.push((await tokenCall(mf, token, { base, body: { agent: "new-agent", role: "reader" } })).status);
    got.push((await revoke(mf, token, { agent: "new-agent" }, { base })).status);
    assert.deepEqual(got, want, role);
  }
});

test("only the holder, a coordinator or an admin can release a lease, and a forced release names the actor", async () => {
  const base = channel("forced");
  const holder = await issueToken(mf, secret, "m5-worker-1", "worker", {}, { base });
  const other = await issueToken(mf, secret, "m5-worker-2", "worker", {}, { base });
  const sender = await issueToken(mf, secret, "fork-agent", "sender", {}, { base });
  const coordinator = await issueToken(mf, secret, "m5-coordinator", "coordinator", {}, { base });
  assert.equal(
    (await take(mf, undefined, { key: "issue:7", kind: "work" }, { token: holder.token, base })).status,
    201,
  );
  const notHolder = await release(mf, undefined, "issue:7", { token: other.token, base });
  assert.deepEqual([notHolder.status, notHolder.body.error.code], [403, "not_holder"]);
  const noRole = await release(mf, undefined, "issue:7", { token: sender.token, base });
  assert.deepEqual([noRole.status, noRole.body.error.code], [403, "forbidden"]);
  // A coordinator must say why. Without a reason the lease stays.
  const noReason = await release(mf, undefined, "issue:7", { token: coordinator.token, base });
  assert.deepEqual(
    [noReason.status, noReason.body.error.code, noReason.body.lease.holder],
    [400, "bad_request", "m5-worker-1"],
  );
  assert.equal((await listLeases(mf, undefined, { token: holder.token, base })).body.leases.length, 1);
  const forced = await release(mf, undefined, "issue:7", {
    token: coordinator.token,
    base,
    reason: "the worker session ended",
  });
  assert.deepEqual([forced.status, forced.body.op, forced.body.holder], [200, "release", "m5-worker-1"]);
  const log = (await replay(mf, "", { token: holder.token, base })).body.messages;
  const last = log.at(-1);
  assert.deepEqual(
    [last.kind, last.from, last.lease.op, last.lease.holder],
    ["lease", "m5-coordinator", "release", "m5-worker-1"],
  );
  assert.equal(last.body, "m5-coordinator released issue:7 of m5-worker-1 (forced release: the worker session ended)");
  // The Worker writes its log line asynchronously: wait for it with a deadline (issue #223).
  await waitForLog(
    broker.console,
    `coor: audit {"who":"m5-coordinator (token ${coordinator.token_id})","what":"forced_release","target":"lease issue:7 of m5-worker-1","why":"the worker session ended","when":"`,
    "the forced_release audit line",
  );
  assert.deepEqual((await listLeases(mf, undefined, { token: holder.token, base })).body.leases, []);
  // The key is free: the other worker can take it.
  assert.equal((await take(mf, undefined, { key: "issue:7", kind: "work" }, { token: other.token, base })).status, 201);
});

test("only the admin secret or an admin token can use the token routes", async () => {
  const base = channel("admin");
  const body = { agent: "m5-worker-1", role: "worker" };
  for (const bearer of [
    undefined,
    "wrong",
    newAdminSecret(),
    fakeToken(),
    `${secret}x`,
    secret.slice(0, -1),
    "dev:agent:admin",
  ]) {
    const res = await tokenCall(mf, bearer, { base, body });
    assert.deepEqual([res.status, res.body.error.code], [401, "unauthorized"], "issue");
    assert.equal((await listTokens(mf, bearer, { base })).status, 401, "list");
    assert.equal((await revoke(mf, bearer, { all: true }, { base })).status, 401, "revoke");
  }
  assert.deepEqual((await listTokens(mf, secret, { base })).body, { tokens: [] }, "a refused request stored nothing");
  // The admin secret is not an agent: it cannot read or send.
  assert.deepEqual(await code(send(mf, { body: "x" }, { token: secret, base })), [401, "unauthorized"]);
  assert.equal((await replay(mf, "", { token: secret, base })).status, 401);
  // An admin token works in its channel only.
  const admin = await issueToken(mf, secret, "m5-coordinator", "admin", {}, { base });
  const worker = await issueToken(mf, admin.token, "m5-worker-1", "worker", {}, { base });
  assert.equal(worker.issued_by, `m5-coordinator (token ${admin.token_id})`);
  assert.equal(admin.issued_by, "admin secret");
  assert.equal(
    (await tokenCall(mf, admin.token, { base: channel("other"), body })).status,
    401,
    "a token of a different channel",
  );
  assert.equal((await replay(mf, "", { token: worker.token, base: channel("other") })).status, 401);
});

test("a broker with no admin secret, or a short one, accepts no admin secret", async () => {
  const short = await startTokenBroker({ secret: "short-secret" });
  try {
    assert.equal((await tokenCall(short.mf, "short-secret", { body: { agent: "a", role: "admin" } })).status, 401);
    assert.equal((await tokenCall(short.mf, "", { body: { agent: "a", role: "admin" } })).status, 401);
  } finally {
    await short.mf.dispose();
  }
});

test("the issue answer shows the token one time; the list has no token and no hash", async () => {
  const base = channel("issue");
  const res = await tokenCall(mf, secret, {
    base,
    body: { agent: "m5-worker-2", role: "sender", ttl_days: 7, limits: { streams: 2 } },
  });
  assert.equal(res.status, 201);
  assert.equal(res.headers.get("Cache-Control"), "no-store");
  const { token, token_id, ...rest } = res.body;
  assert.match(token, /^coor1\.[0-9a-f]{16}\.[A-Za-z0-9_-]{43}$/);
  assert.equal(token.split(".")[1], token_id);
  assert.deepEqual(Object.keys(rest).sort(), [
    "agent",
    "expires_at",
    "issued_at",
    "issued_by",
    "limits",
    "role",
    "state",
  ]);
  assert.deepEqual(rest.limits, { messages_per_minute: 60, body_bytes: 8192, streams: 2, leases: 0 });
  assert.equal(Date.parse(rest.expires_at) - Date.parse(rest.issued_at), 7 * 24 * 60 * 60 * 1000);
  const list = await listTokens(mf, secret, { base });
  assert.equal(list.status, 200);
  assert.deepEqual(list.body.tokens, [{ token_id, ...rest }]);
  assert.ok(!JSON.stringify(list.body).includes(token.split(".")[2]));
});

test("bad input to a token route is refused and stores nothing", async () => {
  const base = channel("bad-input");
  const call = async (options) => {
    const res = await tokenCall(mf, secret, { base, ...options });
    return [res.status, res.body.error?.code];
  };
  assert.deepEqual(await call({ body: { agent: "all", role: "worker" } }), [400, "bad_request"]);
  assert.deepEqual(await call({ body: { agent: "a", role: "root" } }), [400, "bad_request"]);
  assert.deepEqual(await call({ body: { agent: "a", role: "worker", from: "b" } }), [400, "bad_request"]);
  assert.deepEqual(await call({ body: "{" }), [400, "bad_request"]);
  assert.deepEqual(await call({ body: "x".repeat(20000) }), [413, "too_large"]);
  assert.deepEqual(await call({ body: '{"agent":"a","role":"worker"}', headers: { "Content-Type": "text/plain" } }), [
    400,
    "bad_request",
  ]);
  assert.deepEqual(await call({ path: "/revoke", body: {} }), [400, "bad_request"]);
  assert.deepEqual(await call({ path: "/revoke", body: { token_id: "0123456789abcdef" } }), [404, "not_found"]);
  assert.deepEqual(await call({ path: "/revoke", method: "GET" }), [405, "method_not_allowed"]);
  assert.deepEqual(await call({ method: "DELETE" }), [405, "method_not_allowed"]);
  assert.deepEqual(await call({ path: "/other", method: "GET" }), [404, "not_found"]);
  // A query is refused, so a token or the secret can never be in a URL.
  assert.deepEqual(await call({ path: `?token=${fakeToken()}`, method: "GET" }), [400, "bad_request"]);
  assert.deepEqual((await listTokens(mf, secret, { base })).body, { tokens: [] });
});

test("the sender is the agent of the token; a forged sender is refused or ignored", async () => {
  const base = channel("identity");
  const { token } = await issueToken(mf, secret, "m5-worker-1", "sender", {}, { base });
  const stored = await (await send(mf, { body: "hello" }, { token, base })).json();
  assert.equal(stored.from, "m5-worker-1");
  // A client value for a broker field is refused (docs/protocol.md, section 4).
  assert.deepEqual(await code(send(mf, { body: "forged", from: "m5-coordinator" }, { token, base })), [
    400,
    "bad_request",
  ]);
  // Internal headers of a client do not get to the channel object.
  const forged = {
    "x-coor-agent": "m5-coordinator",
    "x-coor-auth": '{"kind":"dev","agent":"m5-coordinator","role":"admin"}',
  };
  const second = await (await send(mf, { body: "with headers" }, { token, base, headers: forged })).json();
  assert.equal(second.from, "m5-worker-1");
  assert.equal((await tokenCall(mf, token, { base, method: "GET", headers: forged })).status, 403);
  const log = (await replay(mf, "", { token, base })).body.messages;
  assert.deepEqual(
    log.map((m) => [m.from, m.body]),
    [
      ["m5-worker-1", "hello"],
      ["m5-worker-1", "with headers"],
    ],
  );
});

test("a message that holds a token is refused and not stored", async () => {
  const base = channel("leak");
  const { token } = await issueToken(mf, secret, "m5-worker-1", "sender", {}, { base });
  const reader = await issueToken(mf, secret, "m5-reader", "reader", {}, { base });
  for (const leaked of [fakeToken(), token]) {
    assert.deepEqual(await code(send(mf, { body: `my token is ${leaked} ok` }, { token, base })), [400, "bad_request"]);
  }
  assert.equal((await replay(mf, "", { token: reader.token, base })).body.last_seq, 0);
  // The live token in the text is out of its holder's control: the leak check revoked it (#154).
  assert.equal((await replay(mf, "", { token, base })).status, 401);
});

test("a lease key, a module or a reason that holds a token is refused, and nothing goes into the log or the lease list", async () => {
  const base = channel("leak-lease");
  const { token } = await issueToken(mf, secret, "m5-worker-1", "worker", {}, { base });
  const coordinator = await issueToken(mf, secret, "m5-coordinator", "coordinator", {}, { base });
  // A live token of a different agent: the leak check revokes it at its first refusal (#154), and each later text is refused the same way.
  const victim = await issueToken(mf, secret, "m5-victim", "reader", {}, { base });
  for (const leaked of [victim.token, fakeToken()]) {
    const asKey = await take(mf, undefined, { key: `file:${leaked}`, kind: "file" }, { token, base });
    assert.deepEqual([asKey.status, asKey.body.error.code], [400, "bad_request"], "lease key");
    const inFolder = await take(mf, undefined, { key: `file:docs/${leaked}/notes.md`, kind: "file" }, { token, base });
    assert.deepEqual([inFolder.status, inFolder.body.error.code], [400, "bad_request"], "lease key with a folder");
    const asModule = await take(
      mf,
      undefined,
      { key: "issue:7", kind: "work", modules: ["docs", `crates/${leaked}`] },
      { token, base },
    );
    assert.deepEqual([asModule.status, asModule.body.error.code], [400, "bad_request"], "module");
    const asRelease = await release(mf, undefined, `file:${leaked}`, { token, base });
    assert.deepEqual([asRelease.status, asRelease.body.error.code], [400, "bad_request"], "release key");
    assert.ok(
      !JSON.stringify([asKey.body, asModule.body, asRelease.body]).includes(leaked),
      "the refusal does not repeat the token",
    );
  }
  // A reason goes into the `lease` message of a forced release.
  assert.equal((await take(mf, undefined, { key: "issue:8", kind: "work" }, { token, base })).status, 201);
  const asReason = await release(mf, undefined, "issue:8", {
    token: coordinator.token,
    base,
    reason: `see ${victim.token}`,
  });
  assert.deepEqual([asReason.status, asReason.body.error.code], [400, "bad_request"], "reason");
  assert.equal((await replay(mf, "", { token: victim.token, base })).status, 401, "the leaked token is revoked");
  const log = (await replay(mf, "", { token, base })).body;
  assert.deepEqual(
    log.messages.map((m) => m.body),
    ["m5-worker-1 took issue:8 (work)"],
  );
  const leases = (await listLeases(mf, undefined, { token, base })).body.leases;
  assert.deepEqual(
    leases.map((lease) => lease.key),
    ["issue:8"],
  );
  // A channel name with the form of a token is refused before a request gets to the channel object.
  const named = await mf.dispatchFetch(`http://localhost/v1/channels/NeoTech/${fakeToken()}/messages`, {
    headers: { Authorization: `Bearer ${token}` },
  });
  assert.deepEqual([named.status, (await named.json()).error.code], [400, "bad_channel"]);
});

test("a revoked token can no longer send or monitor, at once", async () => {
  const base = channel("revoke");
  const victim = await issueToken(mf, secret, "m5-worker-1", "worker", {}, { base });
  const other = await issueToken(mf, secret, "m5-worker-2", "worker", {}, { base });
  const stream = await openStream(mf, { token: victim.token, base, subscribe: 0 });
  const kept = await openStream(mf, { token: other.token, base, subscribe: 0 });
  assert.equal((await send(mf, { body: "before" }, { token: victim.token, base })).status, 201);
  await stream.until(() => stream.messages().length === 1, "the message before the revoke");

  const res = await revoke(mf, secret, { token_id: victim.token_id }, { base });
  assert.deepEqual([res.status, res.body], [200, { revoked: [victim.token_id] }]);
  await stream.until(() => stream.closeCode() !== null, "the stream of the revoked token closes");
  assert.equal(stream.closeCode(), 4401);

  assert.deepEqual(await code(send(mf, { body: "after" }, { token: victim.token, base })), [401, "unauthorized"]);
  const read = await replay(mf, "", { token: victim.token, base });
  assert.deepEqual([read.status, read.body.error.message], [401, "the token is revoked"]);
  await assert.rejects(openStream(mf, { token: victim.token, base }), /HTTP 401/);

  // The other agent still works and saw no message of the revoked token after the revoke.
  assert.equal((await send(mf, { body: "from the other" }, { token: other.token, base })).status, 201);
  await kept.until(() => kept.messages().length === 2, "the other stream stays open");
  assert.deepEqual(
    kept.messages().map((m) => m.body),
    ["before", "from the other"],
  );
  assert.equal(stream.messages().length, 1, "the closed stream got no more messages");
  assert.equal(kept.closeCode(), null);
  kept.close();
  assert.deepEqual((await revoke(mf, secret, { token_id: victim.token_id }, { base })).body, { revoked: [] });
});

test("rotation: the new token works before and after the revoke of the old one", async () => {
  const base = channel("rotate");
  const old = await issueToken(mf, secret, "m5-worker-1", "worker", {}, { base });
  const next = await issueToken(mf, secret, "m5-worker-1", "worker", {}, { base });
  assert.equal((await send(mf, { body: "old" }, { token: old.token, base })).status, 201);
  assert.equal((await send(mf, { body: "new" }, { token: next.token, base })).status, 201);
  await revoke(mf, secret, { token_id: old.token_id }, { base });
  assert.equal((await send(mf, { body: "old again" }, { token: old.token, base })).status, 401);
  const stored = await (await send(mf, { body: "new again" }, { token: next.token, base })).json();
  assert.deepEqual([stored.from, stored.seq], ["m5-worker-1", 3]);
  const states = (await listTokens(mf, secret, { base })).body.tokens.map((t) => [t.token_id, t.state]);
  assert.deepEqual(
    states.sort(),
    [
      [old.token_id, "revoked"],
      [next.token_id, "live"],
    ].sort(),
  );
});

test("revoke by agent ends each token of that agent; the kill switch ends each token of the channel", async () => {
  const base = channel("kill");
  const admin = await issueToken(mf, secret, "m5-coordinator", "admin", {}, { base });
  const a1 = await issueToken(mf, admin.token, "m5-worker-1", "worker", {}, { base });
  const a2 = await issueToken(mf, admin.token, "m5-worker-1", "reader", {}, { base });
  const b = await issueToken(mf, admin.token, "m5-worker-2", "worker", {}, { base });
  const works = async (t) => (await replay(mf, "", { token: t.token, base })).status === 200;
  const streams = [
    await openStream(mf, { token: a2.token, base, subscribe: 0 }),
    await openStream(mf, { token: b.token, base, subscribe: 0 }),
  ];

  const byAgent = await revoke(mf, admin.token, { agent: "m5-worker-1" }, { base });
  assert.deepEqual(byAgent.body.revoked.sort(), [a1.token_id, a2.token_id].sort());
  assert.deepEqual([await works(a1), await works(a2), await works(b), await works(admin)], [false, false, true, true]);
  await streams[0].until(() => streams[0].closeCode() === 4401, "the stream of the agent closes");
  assert.equal(streams[1].closeCode(), null);

  const all = await revoke(mf, admin.token, { all: true }, { base });
  assert.deepEqual(all.body.revoked.sort(), [b.token_id, admin.token_id].sort());
  assert.deepEqual([await works(b), await works(admin)], [false, false]);
  await streams[1].until(() => streams[1].closeCode() === 4401, "each stream closes");
  assert.equal(
    (await tokenCall(mf, admin.token, { base, body: { agent: "x", role: "admin" } })).status,
    401,
    "the revoked admin token cannot issue",
  );
  // A different channel is not changed, and the admin secret can issue again.
  const elsewhere = await issueToken(mf, secret, "m5-worker-1", "worker", {}, { base: channel("kill-other") });
  await revoke(mf, secret, { all: true }, { base });
  assert.equal((await replay(mf, "", { token: elsewhere.token, base: channel("kill-other") })).status, 200);
  const again = await issueToken(mf, secret, "m5-worker-1", "worker", {}, { base });
  assert.equal(await works(again), true);
});

test("identity reports the caller's role and agent only and refuses revoked or cross-channel tokens", async () => {
  const base = channel("identity");
  const { token, token_id: id } = await issueToken(mf, secret, "agent", "reader", {}, { base });
  const identity = (bearer, url = base) =>
    mf.dispatchFetch(`${url}/identity`, {
      headers: { Authorization: `Bearer ${bearer}` },
    });
  const answer = await identity(token);
  assert.equal(answer.status, 200);
  assert.equal(answer.headers.get("Cache-Control"), "no-store");
  assert.deepEqual(await answer.json(), { role: "reader", agent: "agent" });
  assert.equal((await identity(token, channel("identity-other"))).status, 401);
  assert.equal((await identity(secret)).status, 401);
  assert.equal((await revoke(mf, secret, { token_id: id }, { base })).status, 200);
  assert.equal((await identity(token)).status, 401);
});
