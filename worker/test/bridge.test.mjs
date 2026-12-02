// The GitHub bridge of NeoTech/agent-swarm#202: the `bridge` role holds `issue:<N>` leases for `github:<login>` agents only, a coor agent sees them as held, and the console shows them as GitHub only. Local workerd through Miniflare; no Cloudflare account and no GitHub.

import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { BASE, auth, listLeases, next, release, replay, send, startBroker, take } from "./support/broker.mjs";
import { issueToken, startTokenBroker } from "./support/tokens.mjs";

let count = 0;
const channel = (name) => BASE.replace("NeoTech/Camcraft", `example/${name}-${++count}`);
const BRIDGE = "gh-bridge:bridge";

/** One call of the bridge route. `who` is a local test identity, or `{ token }` for a real token. */
async function bridge(mf, body, { base = BASE, who = BRIDGE, token, method = "POST" } = {}) {
  const headers = token === undefined ? auth(who) : { Authorization: `Bearer ${token}` };
  const response = await mf.dispatchFetch(`${base}/bridge/leases`, {
    method,
    headers: { ...headers, "Content-Type": "application/json" },
    ...(method === "POST" ? { body: typeof body === "string" ? body : JSON.stringify(body) } : {}),
  });
  return { status: response.status, body: await response.json() };
}
const hold = (holder, issue, extra = {}) => ({ op: "take", key: `issue:${issue}`, holder, ...extra });
const end = (holder, issue, extra = {}) => ({ op: "release", key: `issue:${issue}`, holder, ...extra });

async function broker(t, bindings = {}) {
  const mf = await startBroker({ bindings });
  t.after(() => mf.dispose());
  return mf;
}

test("a bridge lease is held for the coor fleet: a take gets lease_held and coor next skips it", async (t) => {
  const mf = await broker(t);
  const base = channel("held");
  const taken = await bridge(mf, hold("github:sam", 7), { base });
  assert.equal(taken.status, 201, JSON.stringify(taken.body));
  assert.deepEqual([taken.body.key, taken.body.kind, taken.body.holder], ["issue:7", "work", "github:sam"]);
  const refused = await take(mf, "m5-worker-1", { key: "issue:7", kind: "work" }, { base });
  assert.equal(refused.status, 409);
  assert.equal(refused.body.error.code, "lease_held");
  assert.equal(refused.body.lease.holder, "github:sam");
  const picked = await next(mf, "m5-worker-1", { candidates: [{ issue: 7, lane: "bug" }], limits: {} }, { base });
  assert.equal(picked.status, 409);
  assert.deepEqual(picked.body.skipped.leased, [7]);
  // A coordinator can still end it, with a reason, as each lease (docs/permissions.md, row 6).
  assert.equal((await release(mf, "lead:coordinator", "issue:7", { base, reason: "claim checked" })).status, 200);
  // The lease message names the holder; the bridge agent is the sender.
  const messages = (await replay(mf, "", { base })).body.messages.filter((m) => m.kind === "lease");
  assert.equal(messages[0].from, "gh-bridge");
  assert.equal(messages[0].body, "github:sam took issue:7 (work)");
});

test("the bridge renews and links its lease, and a release with a reason ends it", async (t) => {
  const mf = await broker(t);
  const base = channel("link");
  assert.equal((await bridge(mf, hold("github:sam", 8), { base })).status, 201);
  const renewed = await bridge(mf, hold("github:sam", 8), { base });
  assert.equal(renewed.status, 200);
  const linked = await bridge(mf, hold("github:sam", 8, { pr: 31, branch: "sam/fix-8" }), { base });
  assert.equal(linked.status, 200);
  assert.deepEqual([linked.body.pr, linked.body.branch], [31, "sam/fix-8"]);
  const ended = await bridge(mf, end("github:sam", 8, { reason: "claim stale" }), { base });
  assert.equal(ended.status, 200, JSON.stringify(ended.body));
  assert.equal((await listLeases(mf, "reader-1:reader", { base })).body.leases.length, 0);
  const bodies = (await replay(mf, "", { base })).body.messages.map((m) => m.body);
  assert.ok(bodies.includes("github:sam linked issue:8 to branch sam/fix-8 and pull request 31"), bodies.join("\n"));
  assert.ok(bodies.includes("github:sam released issue:8 (claim stale)"), bodies.join("\n"));
  assert.equal((await bridge(mf, end("github:sam", 8), { base })).status, 404);
});

test("a bridge renewal sets the full link: a closed pull request leaves the lease", async (t) => {
  const mf = await broker(t);
  const base = channel("unlink");
  assert.equal((await bridge(mf, hold("github:sam", 8, { pr: 31, branch: "sam/fix-8" }), { base })).status, 201);
  // The claimant closed the pull request and keeps the claim: the bridge sends null, and the link goes.
  const cleared = await bridge(mf, hold("github:sam", 8, { pr: null, branch: null }), { base });
  assert.equal(cleared.status, 200, JSON.stringify(cleared.body));
  assert.deepEqual([cleared.body.pr, cleared.body.branch], [undefined, undefined]);
  const lease = (await listLeases(mf, "reader-1:reader", { base })).body.leases[0];
  assert.deepEqual([lease.holder, lease.pr, lease.branch], ["github:sam", undefined, undefined]);
  // A pull request with no branch the broker takes: the pull request only.
  const prOnly = await bridge(mf, hold("github:sam", 8, { pr: 32 }), { base });
  assert.deepEqual([prOnly.status, prOnly.body.pr, prOnly.body.branch], [200, 32, undefined]);
  // A coor agent keeps the old rule: null on a renewal is "no change".
  assert.equal((await take(mf, "m5-worker-1", { key: "issue:9", kind: "work", pr: 5 }, { base })).status, 201);
  const kept = await take(mf, "m5-worker-1", { key: "issue:9", kind: "work" }, { base });
  assert.deepEqual([kept.status, kept.body.pr], [200, 5]);
});

test("the legacy GitHub login forms are held, and each other form is refused", async (t) => {
  const mf = await broker(t);
  const base = channel("logins");
  for (const [login, issue] of [
    ["old-user-", 11],
    ["a--b", 12],
  ])
    assert.equal((await bridge(mf, hold(`github:${login}`, issue), { base })).status, 201, login);
  for (const holder of ["github:sam/x", "github:sam:x", "github:sam kim", "github:sam\n", "github:sam\u0000"])
    assert.equal((await bridge(mf, hold(holder, 13), { base })).status, 400, JSON.stringify(holder));
});

test("the bridge cannot take, renew or end the lease of a coor agent or of a different contributor", async (t) => {
  const mf = await broker(t);
  const base = channel("own");
  assert.equal((await take(mf, "m5-worker-1", { key: "issue:9", kind: "work" }, { base })).status, 201);
  const held = await bridge(mf, hold("github:sam", 9), { base });
  assert.deepEqual([held.status, held.body.error.code, held.body.lease.holder], [409, "lease_held", "m5-worker-1"]);
  const notHolder = await bridge(mf, end("github:sam", 9), { base });
  assert.deepEqual([notHolder.status, notHolder.body.error.code], [403, "not_holder"]);
  assert.equal((await bridge(mf, hold("github:kim", 10), { base })).status, 201);
  assert.equal((await bridge(mf, hold("github:sam", 10), { base })).status, 409);
  assert.equal((await bridge(mf, end("github:sam", 10), { base })).status, 403);
  const leases = (await listLeases(mf, "reader-1:reader", { base })).body.leases.map((l) => [l.key, l.holder]);
  assert.deepEqual(leases, [
    ["issue:10", "github:kim"],
    ["issue:9", "m5-worker-1"],
  ]);
});

test("the bridge route checks its input at the edge", async (t) => {
  const mf = await broker(t);
  const base = channel("input");
  for (const body of [
    hold("m5-worker-1", 1),
    hold("github:Sam", 1),
    hold("github:-sam", 1),
    hold("github:", 1),
    hold(`github:${"a".repeat(40)}`, 1),
    { op: "take", key: "review", holder: "github:sam", pr: 3 },
    { op: "take", key: "file:src/a.ts", holder: "github:sam" },
    { op: "take", key: "coordinator:main", holder: "github:sam" },
    hold("github:sam", 1, { kind: "review" }),
    hold("github:sam", 1, { modules: ["src"] }),
    hold("github:sam", 1, { pr: 0 }),
    hold("github:sam", 1, { branch: "a..b" }),
    hold("github:sam", 1, { reason: "x" }),
    end("github:sam", 1, { pr: 3 }),
    end("github:sam", 1, { reason: "" }),
    { op: "steal", key: "issue:1", holder: "github:sam" },
    "not json",
  ])
    assert.equal((await bridge(mf, body, { base })).status, 400, JSON.stringify(body));
  assert.equal((await bridge(mf, null, { base, method: "GET" })).status, 405);
  const query = await mf.dispatchFetch(`${base}/bridge/leases?x=1`, { method: "POST", headers: auth(BRIDGE) });
  assert.equal(query.status, 400);
  await query.json();
});

test("only the bridge role can use the bridge route", async (t) => {
  const mf = await broker(t);
  const base = channel("roles");
  for (const role of ["reader", "sender", "worker", "coordinator", "admin", "channel-admin"]) {
    const answer = await bridge(mf, hold("github:sam", 2), { base, who: `agent-1:${role}` });
    assert.equal(answer.status, 403, role);
  }
  assert.equal((await listLeases(mf, "reader-1:reader", { base })).body.leases.length, 0);
});

test("a bridge token can do nothing else: no send, read, stream, own lease, next, heartbeat, queue or tokens", async (t) => {
  const mf = await broker(t);
  const base = channel("limits");
  const who = BRIDGE;
  const call = async (path, init = {}) => {
    const response = await mf.dispatchFetch(`${base}${path}`, {
      ...init,
      headers: { ...auth(who), "Content-Type": "application/json", ...(init.headers ?? {}) },
    });
    await response.arrayBuffer();
    return response.status;
  };
  assert.equal((await send(mf, { to: "all", body: "hello" }, { agent: who, base })).status, 403);
  assert.equal((await replay(mf, "", { agent: who, base })).status, 403);
  assert.equal(await call("/stream", { headers: { Upgrade: "websocket" } }), 403);
  assert.equal((await take(mf, who, { key: "issue:3", kind: "work" }, { base })).status, 403);
  assert.equal((await release(mf, who, "issue:3", { base })).status, 403);
  assert.equal((await next(mf, who, { candidates: [{ issue: 3, lane: "bug" }], limits: {} }, { base })).status, 403);
  assert.equal(await call("/heartbeat", { method: "POST", body: "{}" }), 403);
  const enqueue = { op: "enqueue", kind: "merge", pr: 3, head: "a".repeat(40), base: "main" };
  assert.equal(await call("/queue", { method: "POST", body: JSON.stringify(enqueue) }), 403);
  assert.equal(await call("/queue", { method: "POST", body: JSON.stringify({ op: "list", kind: "merge" }) }), 403);
  for (const path of ["/presence", "/audit", "/metrics", "/console", "/tokens"])
    assert.equal(await call(path), 403, path);
  // What it can do: its role, the lease list and the bridge route.
  const identity = await mf.dispatchFetch(`${base}/identity`, { headers: auth(who) });
  assert.deepEqual(await identity.json(), { role: "bridge", agent: "gh-bridge" });
  assert.equal((await listLeases(mf, who, { base })).status, 200);
  assert.equal((await bridge(mf, hold("github:sam", 3), { base })).status, 201);
});

test("the console shows a github: holder as GitHub only", async (t) => {
  const password = randomBytes(32).toString("base64url");
  const mf = await broker(t, {
    COOR_WEB_CONSOLE_VIEW: `viewer:${createHash("sha256").update(password).digest("hex")}`,
  });
  const base = channel("console");
  assert.equal((await bridge(mf, hold("github:sam", 4), { base })).status, 201);
  const response = await mf.dispatchFetch(`${base.replace("http:", "https:")}/console`, {
    headers: { Authorization: `Basic ${Buffer.from(`viewer:${password}`).toString("base64")}` },
  });
  assert.equal(response.status, 200);
  const snapshot = await response.json();
  const sam = snapshot.agents.find((agent) => agent.agent_id === "github:sam");
  assert.deepEqual([sam.role, sam.github_only, sam.token_state, sam.connected], ["github-only", true, "none", false]);
  assert.ok(snapshot.leases.some((lease) => lease.holder === "github:sam" && lease.key === "issue:4"));
});

test("a bridge token: its lease limit counts github: leases, and no token or secret reaches a log or an answer", async () => {
  const { mf, secret, console: lines } = await startTokenBroker();
  try {
    const issued = await issueToken(mf, secret, "gh-bridge", "bridge", { limits: { leases: 1 } });
    const worker = await issueToken(mf, secret, "m5-worker-1", "worker");
    assert.equal(issued.role, "bridge");
    assert.equal(issued.limits.messages_per_minute, 0);
    const defaults = await issueToken(mf, secret, "gh-bridge-2", "bridge");
    assert.equal(defaults.limits.leases, 64);
    assert.equal((await take(mf, "", { key: "issue:5", kind: "work" }, { token: worker.token })).status, 201);
    assert.equal((await bridge(mf, hold("github:sam", 6), { token: issued.token })).status, 201);
    const full = await bridge(mf, hold("github:kim", 7), { token: issued.token });
    assert.deepEqual([full.status, full.body.error.code], [409, "lease_limit"]);
    assert.equal((await bridge(mf, hold("github:sam", 6), { token: issued.token })).status, 200, "a renewal");
    // The token form is a valid branch name, so only the token check refuses it.
    const leak = await bridge(mf, hold("github:sam", 6, { branch: issued.token }), { token: issued.token });
    assert.equal(leak.status, 400);
    const withSecret = await bridge(mf, end("github:sam", 6, { reason: issued.token }), { token: issued.token });
    assert.equal(withSecret.status, 400);
    assert.ok(!JSON.stringify([leak.body, withSecret.body]).includes(issued.token));
    assert.ok(!lines().includes(issued.token) && !lines().includes(worker.token) && !lines().includes(secret));
  } finally {
    await mf.dispose();
  }
});
