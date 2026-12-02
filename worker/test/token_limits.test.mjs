// Local tests of the token limits, the local test identity and the "no secret at rest, no secret in the log" rule (NeoTech/agent-swarm#6, NeoTech/agent-swarm#19 items 2 and 4) in workerd through Miniflare. Each secret and each token is made in the test run. No Cloudflare account is used.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, readFile, readdir, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { listLeases, newNonce, next, openStream, release, replay, send, startBroker, take } from "./support/broker.mjs";
import { issueToken, listTokens, revoke, startTokenBroker, tokenCall } from "./support/tokens.mjs";
import { waitFor, waitForLog } from "./support/wait.mjs";

let mf;
let secret;
before(async () => {
  ({ mf, secret } = await startTokenBroker());
});
after(async () => {
  await mf?.dispose();
});

const channel = (name) => `http://localhost/v1/channels/NeoTech/${name}`;

test("the message rate of a token: HTTP 429 with Retry-After above it, and no message is stored", async () => {
  const base = channel("rate");
  const slow = await issueToken(mf, secret, "m5-worker-1", "sender", { limits: { messages_per_minute: 3 } }, { base });
  const free = await issueToken(mf, secret, "m5-worker-2", "sender", {}, { base });
  const first = { body: "one", nonce: newNonce() };
  assert.equal((await send(mf, first, { token: slow.token, base })).status, 201);
  // A retry of a stored message stores nothing and does not count.
  assert.equal((await send(mf, first, { token: slow.token, base })).status, 200);
  assert.equal((await send(mf, { body: "two" }, { token: slow.token, base })).status, 201);
  assert.equal((await send(mf, { body: "three" }, { token: slow.token, base })).status, 201);
  const over = await send(mf, { body: "four" }, { token: slow.token, base });
  assert.equal(over.status, 429);
  const wait = Number(over.headers.get("Retry-After"));
  assert.ok(wait >= 1 && wait <= 60, `Retry-After ${wait}`);
  assert.equal((await over.json()).error.code, "rate_limited");
  // The limit is for one token. A different token of the channel still sends.
  assert.equal((await send(mf, { body: "other" }, { token: free.token, base })).status, 201);
  const log = (await replay(mf, "", { token: free.token, base })).body.messages;
  assert.deepEqual(
    log.map((m) => m.body),
    ["one", "two", "three", "other"],
  );
});

test("a reader token with a send limit still cannot send; a sender with the limit 0 cannot send", async () => {
  const base = channel("rate-zero");
  const reader = await issueToken(
    mf,
    secret,
    "m5-scout-1",
    "reader",
    { limits: { messages_per_minute: 100 } },
    { base },
  );
  assert.equal((await send(mf, { body: "x" }, { token: reader.token, base })).status, 403);
  const muted = await issueToken(mf, secret, "m5-worker-1", "sender", { limits: { messages_per_minute: 0 } }, { base });
  assert.equal((await send(mf, { body: "x" }, { token: muted.token, base })).status, 429);
  assert.equal((await replay(mf, "", { token: muted.token, base })).body.last_seq, 0);
});

test("the message size of a token: HTTP 413 above it", async () => {
  const base = channel("size");
  const small = await issueToken(mf, secret, "m5-worker-1", "sender", { limits: { body_bytes: 16 } }, { base });
  assert.equal((await send(mf, { body: "x".repeat(16) }, { token: small.token, base })).status, 201);
  const over = await send(mf, { body: "x".repeat(17) }, { token: small.token, base });
  assert.equal(over.status, 413);
  assert.equal((await over.json()).error.code, "too_large");
  // The limit counts bytes of UTF-8: 6 characters of 3 bytes are 18 bytes.
  assert.equal((await send(mf, { body: "€".repeat(6) }, { token: small.token, base })).status, 413);
  assert.equal((await send(mf, { body: "€".repeat(5) }, { token: small.token, base })).status, 201);
  assert.equal((await replay(mf, "", { token: small.token, base })).body.last_seq, 2);
});

test("the open streams of a token: HTTP 429 above the limit, and a closed stream frees a place", async () => {
  const base = channel("streams");
  const one = await issueToken(mf, secret, "m5-worker-1", "reader", { limits: { streams: 2 } }, { base });
  const other = await issueToken(mf, secret, "m5-worker-1", "reader", { limits: { streams: 1 } }, { base });
  const first = await openStream(mf, { token: one.token, base, subscribe: 0 });
  const second = await openStream(mf, { token: one.token, base, subscribe: 0 });
  const refusedOpen = async (token) => {
    const res = await mf.dispatchFetch(`${base}/stream`, {
      headers: { Authorization: `Bearer ${token}`, Upgrade: "websocket" },
    });
    if (res.status === 101) {
      res.webSocket.accept();
      res.webSocket.close(1000, "done");
      return null;
    }
    return [res.status, (await res.json()).error.code];
  };
  assert.deepEqual(await refusedOpen(one.token), [429, "rate_limited"]);
  // The count is for one token, not for one agent.
  const third = await openStream(mf, { token: other.token, base, subscribe: 0 });
  assert.deepEqual(await refusedOpen(other.token), [429, "rate_limited"]);
  first.close();
  // Issue #219: an awaited condition with a deadline, not a counted loop of sleeps.
  await waitFor(async () => (await refusedOpen(one.token)) === null, "a closed stream frees a place");
  second.close();
  third.close();
  const none = await issueToken(mf, secret, "m5-worker-2", "reader", { limits: { streams: 0 } }, { base });
  assert.deepEqual(await refusedOpen(none.token), [429, "rate_limited"]);
});

test("the held leases of a token: HTTP 409 lease_limit above the limit; a renewal and a held key are not counted", async () => {
  const base = channel("leases");
  const worker = await issueToken(mf, secret, "m5-worker-1", "worker", { limits: { leases: 2 } }, { base });
  const other = await issueToken(mf, secret, "m5-worker-2", "worker", {}, { base });
  const wide = await issueToken(mf, secret, "m5-coordinator", "coordinator", { limits: { leases: 100 } }, { base });
  assert.deepEqual([worker.limits.leases, other.limits.leases, wide.limits.leases], [2, 8, 100]);
  const takeKey = (t, key) =>
    take(mf, undefined, { key, kind: key.startsWith("file:") ? "file" : "work" }, { token: t.token, base });
  assert.equal((await takeKey(worker, "issue:1")).status, 201);
  assert.equal((await takeKey(worker, "file:CHANGELOG.md")).status, 201);
  const over = await takeKey(worker, "issue:3");
  assert.deepEqual([over.status, over.body.error.code], [409, "lease_limit"]);
  assert.equal((await takeKey(worker, "issue:1")).status, 200, "a renewal is not a new lease");
  // A key that a different agent holds gets the usual answer, not the limit.
  assert.equal((await takeKey(other, "issue:4")).status, 201);
  assert.equal((await takeKey(worker, "issue:4")).body.error.code, "lease_held");
  const held = (await listLeases(mf, undefined, { token: worker.token, base })).body.leases;
  assert.deepEqual(
    held.map((l) => [l.key, l.holder]),
    [
      ["file:CHANGELOG.md", "m5-worker-1"],
      ["issue:1", "m5-worker-1"],
      ["issue:4", "m5-worker-2"],
    ],
  );
  // A release frees a place. The refused take wrote no message.
  assert.equal((await release(mf, undefined, "issue:1", { token: worker.token, base })).status, 200);
  assert.equal((await takeKey(worker, "issue:3")).status, 201);
  const log = (await replay(mf, "", { token: worker.token, base })).body.messages;
  assert.deepEqual(
    log.map((m) => `${m.lease.op} ${m.lease.key}`),
    ["take issue:1", "take file:CHANGELOG.md", "take issue:4", "release issue:1", "take issue:3"],
  );
});

test("a heartbeat on the stream of a reader renews nothing and is no error", async () => {
  const base = channel("reader-heartbeat");
  const worker = await issueToken(mf, secret, "m5-worker-1", "worker", {}, { base });
  const reader = await issueToken(mf, secret, "m5-worker-1", "reader", {}, { base });
  assert.equal(
    (await take(mf, undefined, { key: "issue:1", kind: "work" }, { token: worker.token, base })).status,
    201,
  );
  for (const [t, count] of [
    [reader, 0],
    [worker, 1],
  ]) {
    const stream = await openStream(mf, { token: t.token, base, subscribe: 0 });
    stream.ws.send(JSON.stringify({ op: "heartbeat" }));
    await stream.until(
      (frames) => frames.some((frame) => frame.op === "heartbeat" || frame.op === "error"),
      "the heartbeat answer",
    );
    const answer = stream.frames.find((frame) => frame.op === "heartbeat");
    assert.equal(answer?.leases.length, count, t.role);
    stream.close();
  }
});

test("the local test identity is off on a broker that has an admin secret", async () => {
  const both = await startTokenBroker({ devAuth: true });
  try {
    const base = channel("dev-off");
    for (const dev of ["dev:m5-worker-1", "dev:m5-worker-1:admin"]) {
      assert.equal((await send(both.mf, { body: "x" }, { token: dev, base })).status, 401, dev);
      assert.equal((await replay(both.mf, "", { token: dev, base })).status, 401, dev);
      assert.equal((await tokenCall(both.mf, dev, { base, method: "GET" })).status, 401, dev);
    }
    const real = await issueToken(both.mf, both.secret, "m5-worker-1", "sender", {}, { base });
    assert.equal((await send(both.mf, { body: "x" }, { token: real.token, base })).status, 201);
  } finally {
    await both.mf.dispose();
  }
});

test("the local test identity has a role, and works only on a loopback host", async () => {
  const dev = await startBroker();
  try {
    const base = channel("dev-roles");
    const status = async (token, host = "localhost") =>
      (await send(dev, { body: "x" }, { token, base: base.replace("localhost", host) })).status;
    assert.equal(await status("dev:m5-worker-1"), 201, "the default role is worker");
    assert.equal(await status("dev:m5-scout-1:reader"), 403);
    assert.equal(await status("dev:m5-scout-1:sender"), 201);
    for (const bad of ["dev:m5-worker-1:root", "dev:m5-worker-1:admin:x", "dev:all", "dev:broker", "dev:"]) {
      assert.equal(await status(bad), 401, bad);
    }
    assert.equal(await status("dev:m5-worker-1", "coor.example.workers.dev"), 401, "not a loopback host");
    // The token routes work for the role admin, so a local broker can make real tokens.
    assert.equal((await tokenCall(dev, "dev:m5-worker-1", { base, method: "GET" })).status, 403);
    const real = await issueToken(dev, "dev:m5-coordinator:admin", "m5-worker-2", "reader", {}, { base });
    assert.equal(real.issued_by, "dev:m5-coordinator");
    assert.equal(await status(real.token), 403);
    assert.equal((await replay(dev, "", { token: real.token, base })).status, 200);
    assert.equal(
      (await replay(dev, "", { token: real.token, base: base.replace("localhost", "coor.example.workers.dev") }))
        .status,
      200,
      "a real token needs no loopback host",
    );
  } finally {
    await dev.dispose();
  }
});

/** Each file under a folder, as bytes. */
async function filesOf(folder) {
  const found = [];
  for (const entry of await readdir(folder, { withFileTypes: true, recursive: true })) {
    if (entry.isFile()) found.push(await readFile(join(entry.parentPath, entry.name)));
  }
  return found;
}

test("no token and no admin secret is in the storage of the object or in a log line", async () => {
  const persist = await mkdtemp(join(tmpdir(), "coor-token-test-"));
  const secretsToo = [];
  try {
    const broker = await startTokenBroker({ persist });
    const base = channel("at-rest");
    const admin = await issueToken(broker.mf, broker.secret, "m5-coordinator", "admin", {}, { base });
    const worker = await issueToken(broker.mf, admin.token, "m5-worker-1", "worker", {}, { base });
    assert.equal((await send(broker.mf, { body: "stored" }, { token: worker.token, base })).status, 201);
    // A pasted live token of a different agent is refused and revoked (#154); the worker token stays live.
    const victim = await issueToken(broker.mf, admin.token, "m5-victim", "reader", {}, { base });
    assert.equal((await send(broker.mf, { body: `leak ${victim.token}` }, { token: worker.token, base })).status, 400);
    secretsToo.push(victim.token, victim.token.split(".")[2]);
    assert.equal((await send(broker.mf, { body: "x" }, { token: `${worker.token.slice(0, -1)}_`, base })).status, 401);
    assert.equal((await tokenCall(broker.mf, `${broker.secret}x`, { base, method: "GET" })).status, 401);
    await revoke(broker.mf, broker.secret, { token_id: worker.token_id }, { base });
    assert.equal((await send(broker.mf, { body: "x" }, { token: worker.token, base })).status, 401);
    await revoke(broker.mf, admin.token, { all: true }, { base });
    // Issue #219: wait for the audit lines that the checks below need, not a fixed time, before the broker stops.
    const issued = new RegExp(`"what":"token_issue","target":"token ${worker.token_id} \\(worker\\) for m5-worker-1"`);
    const revoked = new RegExp(
      `"who":"admin secret","what":"token_revoke","target":"token ${worker.token_id}: 1 revoked"`,
    );
    try {
      // The last line is the kill switch (revoke all). waitForLog waits until
      // that line is complete, so the secret check below sees each full line.
      const all = () => [issued, revoked].every((line) => line.test(broker.console()));
      await waitFor(all, "the audit lines");
      await waitForLog(broker.console, /"what":"kill_switch"/, "the kill_switch audit line");
    } finally {
      await broker.mf.dispose();
    }

    const secrets = [
      broker.secret,
      admin.token,
      worker.token,
      admin.token.split(".")[2],
      worker.token.split(".")[2],
      ...secretsToo,
    ];
    assert.equal(secrets.length, 7);
    const files = await filesOf(persist);
    assert.ok(files.length > 0, "the object wrote its storage");
    const stored = Buffer.concat(files);
    assert.ok(stored.includes(Buffer.from(worker.token_id)), "the storage has the token id");
    const lines = broker.console();
    assert.match(lines, issued);
    assert.match(lines, revoked);
    for (const value of secrets) {
      assert.ok(!stored.includes(Buffer.from(value)), "a secret is in the storage");
      assert.ok(!lines.includes(value), "a secret is in a log line");
    }
  } finally {
    await rm(persist, { recursive: true, force: true });
  }
});

test("next and the token: the role worker or more, and the lease limit of the token; a retry with a known nonce gets its lease at the limit", async () => {
  const base = channel("next");
  const sender = await issueToken(mf, secret, "m5-sender", "sender", {}, { base });
  const worker = await issueToken(mf, secret, "m5-worker-1", "worker", { limits: { leases: 1 } }, { base });
  const candidates = [
    { issue: 1, lane: "bug" },
    { issue: 2, lane: "bug" },
  ];
  const refused = await next(mf, undefined, { candidates }, { token: sender.token, base });
  assert.deepEqual([refused.status, refused.body.error.code], [403, "forbidden"]);
  const nonce = newNonce();
  const first = await next(mf, undefined, { candidates, nonce }, { token: worker.token, base });
  assert.deepEqual([first.status, first.body.key, first.body.holder], [201, "issue:1", "m5-worker-1"]);
  // The same request again after a lost answer: the same lease, not a refusal.
  const again = await next(mf, undefined, { candidates, nonce }, { token: worker.token, base });
  assert.deepEqual([again.status, again.body.lease_id], [200, first.body.lease_id]);
  const over = await next(mf, undefined, { candidates }, { token: worker.token, base });
  assert.deepEqual([over.status, over.body.error.code], [409, "lease_limit"]);
  const live = await listLeases(mf, undefined, { token: worker.token, base });
  assert.deepEqual(
    live.body.leases.map((lease) => lease.key),
    ["issue:1"],
  );
});
