// Tests of the permissions model of docs/permissions.md (NeoTech/agent-swarm#24) in workerd through Miniflare: one test for each row of the table of operations and roles (allowed and refused), the channel scope, least privilege, the rule for an outside token and the audit lines. Each secret and each token is made in the test run. No Cloudflare account is used.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { heartbeat, listLeases, next, release, replay, send, take } from "./support/broker.mjs";
import { issueToken, listTokens, revoke, startTokenBroker, tokenCall } from "./support/tokens.mjs";
import { waitForLog } from "./support/wait.mjs";

const ROLES = ["reader", "sender", "worker", "coordinator", "admin"];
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

/** One token for each role in the channel `base`: `tokens.reader`, `tokens.sender`, ... */
async function tokensOf(base) {
  const tokens = {};
  for (const role of ROLES) tokens[role] = await issueToken(mf, secret, `agent-${role}`, role, {}, { base });
  return tokens;
}

/** `[status, error code]` of a lease answer. */
const result = (answer) => [answer.status, answer.body.error?.code ?? null];

async function streamStatus(token, base) {
  const res = await mf.dispatchFetch(`${base}/stream`, {
    headers: { ...(token === undefined ? {} : { Authorization: `Bearer ${token}` }), Upgrade: "websocket" },
  });
  res.webSocket?.accept();
  res.webSocket?.close(1000, "done");
  return res.status;
}

test("row 1, monitor the channel: each role reads; a caller with no token, or with a token that the channel does not know, is refused", async () => {
  const base = channel("perm-monitor");
  const tokens = await tokensOf(base);
  for (const role of ROLES) {
    assert.equal((await replay(mf, "", { token: tokens[role].token, base })).status, 200, `${role} replay`);
    assert.equal(await streamStatus(tokens[role].token, base), 101, `${role} stream`);
    assert.equal(
      (await listLeases(mf, undefined, { token: tokens[role].token, base })).status,
      200,
      `${role} lease list`,
    );
  }
  const none = await mf.dispatchFetch(`${base}/messages`);
  assert.deepEqual([none.status, (await none.json()).error.code], [401, "unauthorized"]);
  assert.equal(await streamStatus(undefined, base), 401);
  await revoke(mf, secret, { token_id: tokens.reader.token_id }, { base });
  assert.equal((await replay(mf, "", { token: tokens.reader.token, base })).status, 401, "a revoked token");
  assert.equal(await streamStatus(tokens.reader.token, base), 401, "a revoked token");
});

test("row 2, send a message: a reader is refused; a sender, a worker, a coordinator and an admin send", async () => {
  const base = channel("perm-send");
  const tokens = await tokensOf(base);
  const want = { reader: 403, sender: 201, worker: 201, coordinator: 201, admin: 201 };
  for (const role of ROLES) {
    const res = await send(mf, { body: `from ${role}` }, { token: tokens[role].token, base });
    assert.equal(res.status, want[role], role);
    const body = await res.json();
    if (want[role] === 403) assert.equal(body.error.code, "forbidden");
    else assert.equal(body.from, `agent-${role}`, "the sender is the agent of the token");
  }
  const log = (await replay(mf, "", { token: tokens.reader.token, base })).body.messages;
  assert.deepEqual(
    log.map((m) => m.from),
    ["agent-sender", "agent-worker", "agent-coordinator", "agent-admin"],
    "a refused send stored nothing",
  );
});

test("row 3, its own lease (take, renew, release): a reader and a sender are refused; the other roles do each step", async () => {
  const base = channel("perm-lease");
  const tokens = await tokensOf(base);
  let issue = 0;
  for (const role of ROLES) {
    const token = tokens[role].token;
    const key = `issue:${++issue}`;
    const allowed = role !== "reader" && role !== "sender";
    const taken = await take(mf, undefined, { key, kind: "work" }, { token, base });
    const renewed = await heartbeat(mf, undefined, { token, base });
    const released = await release(mf, undefined, key, { token, base });
    if (allowed) {
      assert.deepEqual([taken.status, taken.body.holder], [201, `agent-${role}`], role);
      assert.deepEqual([renewed.status, renewed.body.leases.map((lease) => lease.key)], [200, [key]], role);
      assert.deepEqual([released.status, released.body.op], [200, "release"], role);
    } else {
      for (const answer of [taken, renewed, released]) assert.deepEqual(result(answer), [403, "forbidden"], role);
    }
  }
  assert.deepEqual((await listLeases(mf, undefined, { token: tokens.reader.token, base })).body.leases, []);
});

test("row 4, coor next: only a worker, a coordinator or an admin can take the next issue", async () => {
  const base = channel("perm-next");
  const tokens = await tokensOf(base);
  const request = { candidates: [1, 2, 3].map((issue) => ({ issue, lane: "bug" })) };
  let issue = 0;
  for (const role of ROLES) {
    const answer = await next(mf, undefined, request, { token: tokens[role].token, base });
    if (role === "reader" || role === "sender") assert.deepEqual(result(answer), [403, "forbidden"], role);
    else
      assert.deepEqual(
        [answer.status, answer.body.key, answer.body.holder],
        [201, `issue:${++issue}`, `agent-${role}`],
      );
  }
});

test("row 5, its own review lock: a reader and a sender are refused; the other roles take, renew and release it", async () => {
  const base = channel("perm-review");
  const tokens = await tokensOf(base);
  for (const role of ROLES) {
    const token = tokens[role].token;
    const allowed = role !== "reader" && role !== "sender";
    const taken = await take(mf, undefined, { key: "review", kind: "review", pr: 34 }, { token, base });
    const renewed = await heartbeat(mf, undefined, { token, base });
    const released = await release(mf, undefined, "review", { token, base });
    if (allowed) {
      assert.deepEqual([taken.status, taken.body.holder, taken.body.pr], [201, `agent-${role}`, 34], role);
      assert.deepEqual([renewed.status, renewed.body.leases.map((lease) => lease.key)], [200, ["review"]], role);
      assert.deepEqual([released.status, released.body.op], [200, "release"], role);
    } else {
      for (const answer of [taken, renewed, released]) assert.deepEqual(result(answer), [403, "forbidden"], role);
    }
  }
});

test("row 6, forced release of the lease or the review lock of a different agent: only a coordinator with a reason, or an admin; each one is logged", async () => {
  const base = channel("perm-force");
  const tokens = await tokensOf(base);
  const holder = await issueToken(mf, secret, "m5-worker-1", "worker", {}, { base });
  const hold = async (lease) =>
    assert.equal((await take(mf, undefined, lease, { token: holder.token, base })).status, 201);
  const held = async () =>
    (await listLeases(mf, undefined, { token: holder.token, base })).body.leases.map((lease) => [
      lease.key,
      lease.holder,
    ]);
  for (const lease of [
    { key: "issue:7", kind: "work" },
    { key: "review", kind: "review", pr: 34 },
  ]) {
    const key = lease.key;
    await hold(lease);
    for (const role of ["reader", "sender"]) {
      assert.deepEqual(
        result(await release(mf, undefined, key, { token: tokens[role].token, base, reason: "a reason" })),
        [403, "forbidden"],
        `${role} ${key}`,
      );
    }
    assert.deepEqual(
      result(await release(mf, undefined, key, { token: tokens.worker.token, base, reason: "a reason" })),
      [403, "not_holder"],
      `worker ${key}`,
    );
    assert.deepEqual(
      result(await release(mf, undefined, key, { token: tokens.coordinator.token, base })),
      [400, "bad_request"],
      `coordinator with no reason ${key}`,
    );
    assert.deepEqual(await held(), [[key, "m5-worker-1"]], "each refused release left the lease");
    const byCoordinator = await release(mf, undefined, key, {
      token: tokens.coordinator.token,
      base,
      reason: `stale ${key}`,
    });
    assert.deepEqual([byCoordinator.status, byCoordinator.body.holder], [200, "m5-worker-1"], `coordinator ${key}`);
    await hold(lease);
    const byAdmin = await release(mf, undefined, key, { token: tokens.admin.token, base });
    assert.deepEqual([byAdmin.status, byAdmin.body.holder], [200, "m5-worker-1"], `admin ${key}`);
    assert.deepEqual(await held(), []);
  }
  const bodies = (await replay(mf, "", { token: holder.token, base })).body.messages
    .filter((m) => m.lease?.op === "release")
    .map((m) => [m.from, m.body]);
  assert.deepEqual(bodies, [
    ["agent-coordinator", "agent-coordinator released issue:7 of m5-worker-1 (forced release: stale issue:7)"],
    ["agent-admin", "agent-admin released issue:7 of m5-worker-1 (forced release)"],
    ["agent-coordinator", "agent-coordinator released review of m5-worker-1 (forced release: stale review)"],
    ["agent-admin", "agent-admin released review of m5-worker-1 (forced release)"],
  ]);
  // The Worker writes its log lines asynchronously: wait for each with a deadline (issue #223).
  for (const [role, target, why] of [
    ["coordinator", "lease issue:7 of m5-worker-1", "stale issue:7"],
    ["admin", "lease review of m5-worker-1", ""],
  ]) {
    const who = `agent-${role} (token ${tokens[role].token_id})`;
    await waitForLog(
      broker.console,
      `coor: audit {"who":"${who}","what":"forced_release","target":"${target}","why":"${why}","when":"`,
      `${role} audit line`,
    );
  }
});

test("row 7, the tokens and the kill switch: only an admin issues, lists and revokes; each other role is refused and changes nothing", async () => {
  const base = channel("perm-tokens");
  const tokens = await tokensOf(base);
  for (const role of ["reader", "sender", "worker", "coordinator"]) {
    const token = tokens[role].token;
    const calls = [
      await tokenCall(mf, token, { base, body: { agent: "new-agent", role: "reader" } }),
      await listTokens(mf, token, { base }),
      await revoke(mf, token, { token_id: tokens.reader.token_id }, { base }),
      await revoke(mf, token, { agent: "agent-reader" }, { base }),
      await revoke(mf, token, { all: true }, { base }),
    ];
    for (const call of calls) assert.deepEqual([call.status, call.body.error.code], [403, "forbidden"], role);
  }
  const before = (await listTokens(mf, tokens.admin.token, { base })).body.tokens;
  assert.deepEqual(
    [before.length, before.every((token) => token.state === "live")],
    [5, true],
    "the refused calls changed nothing",
  );
  const issued = await tokenCall(mf, tokens.admin.token, {
    base,
    body: { agent: "new-agent", role: "worker", reason: "a new session" },
  });
  assert.deepEqual([issued.status, issued.body.role], [201, "worker"]);
  const one = await revoke(
    mf,
    tokens.admin.token,
    { token_id: issued.body.token_id, reason: "the session ended" },
    { base },
  );
  assert.deepEqual([one.status, one.body.revoked], [200, [issued.body.token_id]]);
  const all = await revoke(mf, tokens.admin.token, { all: true, reason: "a token leaked" }, { base });
  assert.deepEqual([all.status, all.body.revoked.length], [200, 5]);
  for (const role of ROLES)
    assert.equal(
      (await replay(mf, "", { token: tokens[role].token, base })).status,
      401,
      `${role} after the kill switch`,
    );
  // The audit lines: who, what, why and when.
  // The Worker writes its log lines asynchronously: wait for each with a deadline (issue #223).
  const who = `agent-admin (token ${tokens.admin.token_id})`;
  let lines = "";
  for (const [what, target, why] of [
    ["token_issue", `token ${issued.body.token_id} (worker) for new-agent`, "a new session"],
    ["token_revoke", `token ${issued.body.token_id}: 1 revoked`, "the session ended"],
    ["kill_switch", "each token of the channel: 5 revoked, sign-in off, 0 approvals ended", "a token leaked"],
  ]) {
    const start = `coor: audit {"who":"${who}","what":"${what}","target":"${target}","why":"${why}","when":"`;
    // Wait for the full line with the time of the broker: a line can arrive in two chunks.
    const escaped = start.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    lines = await waitForLog(
      broker.console,
      new RegExp(`${escaped}\\d{4}-\\d\\d-\\d\\dT\\d\\d:\\d\\d:\\d\\d\\.\\d{3}Z"`),
      `${what} with the time of the broker`,
    );
  }
  for (const role of ROLES)
    assert.ok(!lines.includes(tokens[role].token.split(".")[2]), "no token is in an audit line");
});

test("channel scope: a token works only in its channel, for each route and each role", async () => {
  const home = channel("perm-scope-a");
  const other = channel("perm-scope-b");
  const tokens = await tokensOf(home);
  const there = await issueToken(mf, secret, "m5-worker-9", "worker", {}, { base: other });
  assert.equal(
    (await take(mf, undefined, { key: "issue:7", kind: "work" }, { token: there.token, base: other })).status,
    201,
  );
  for (const role of ROLES) {
    const token = tokens[role].token;
    const answers = [
      (await replay(mf, "", { token, base: other })).status,
      await streamStatus(token, other),
      (await send(mf, { body: "x" }, { token, base: other })).status,
      (await listLeases(mf, undefined, { token, base: other })).status,
      (await take(mf, undefined, { key: "issue:8", kind: "work" }, { token, base: other })).status,
      (await heartbeat(mf, undefined, { token, base: other })).status,
      (await next(mf, undefined, { candidates: [{ issue: 8, lane: "bug" }] }, { token, base: other })).status,
      (await release(mf, undefined, "issue:7", { token, base: other, reason: "a reason" })).status,
      (await listTokens(mf, token, { base: other })).status,
      (await tokenCall(mf, token, { base: other, body: { agent: "new-agent", role: "reader" } })).status,
      (await revoke(mf, token, { all: true }, { base: other })).status,
    ];
    assert.deepEqual(answers, Array(11).fill(401), role);
  }
  // The other channel has no change: its lease, its token and its empty log.
  const leases = (await listLeases(mf, undefined, { token: there.token, base: other })).body.leases;
  assert.deepEqual(
    leases.map((lease) => [lease.key, lease.holder]),
    [["issue:7", "m5-worker-9"]],
  );
  assert.deepEqual(
    (await listTokens(mf, secret, { base: other })).body.tokens.map((token) => [token.agent, token.state]),
    [["m5-worker-9", "live"]],
  );
  assert.deepEqual(
    (await replay(mf, "", { token: there.token, base: other })).body.messages.map((m) => m.from),
    ["m5-worker-9"],
  );
  // The admin secret is not an agent token: it opens no agent route.
  assert.equal((await replay(mf, "", { token: secret, base: home })).status, 401);
  assert.equal(
    (await take(mf, undefined, { key: "issue:9", kind: "work" }, { token: secret, base: home })).status,
    401,
  );
});

test("least privilege: a token that is issued with no role is a reader", async () => {
  const base = channel("perm-least");
  const res = await tokenCall(mf, secret, { base, body: { agent: "fork-agent" } });
  assert.deepEqual(
    [res.status, res.body.role, res.body.limits.leases, res.body.limits.messages_per_minute],
    [201, "reader", 0, 0],
  );
  const token = res.body.token;
  assert.equal((await replay(mf, "", { token, base })).status, 200);
  assert.equal((await send(mf, { body: "x" }, { token, base })).status, 403);
  assert.deepEqual(result(await take(mf, undefined, { key: "issue:7", kind: "work" }, { token, base })), [
    403,
    "forbidden",
  ]);
  assert.equal((await listTokens(mf, token, { base })).status, 403);
});

test("an outside token never takes a lease that a collaborator holds: not as a reader or a sender on the main channel, and not from an outside channel", async () => {
  const main = channel("perm-main");
  const outside = channel("perm-main-outside");
  const collaborator = await issueToken(mf, secret, "m5-worker-1", "worker", {}, { base: main });
  const reader = await issueToken(mf, secret, "fork-reader", "reader", {}, { base: main });
  const sender = await issueToken(mf, secret, "fork-sender", "sender", {}, { base: main });
  const outsider = await issueToken(mf, secret, "fork-worker", "worker", {}, { base: outside });
  assert.equal(
    (await take(mf, undefined, { key: "issue:7", kind: "work" }, { token: collaborator.token, base: main })).status,
    201,
  );
  for (const token of [reader.token, sender.token]) {
    assert.deepEqual(result(await take(mf, undefined, { key: "issue:7", kind: "work" }, { token, base: main })), [
      403,
      "forbidden",
    ]);
    assert.deepEqual(result(await take(mf, undefined, { key: "issue:8", kind: "work" }, { token, base: main })), [
      403,
      "forbidden",
    ]);
    assert.deepEqual(
      result(await next(mf, undefined, { candidates: [{ issue: 8, lane: "bug" }] }, { token, base: main })),
      [403, "forbidden"],
    );
    assert.deepEqual(result(await release(mf, undefined, "issue:7", { token, base: main })), [403, "forbidden"]);
  }
  // The worker token of the outside channel is not a token of the main channel.
  assert.deepEqual(
    result(await take(mf, undefined, { key: "issue:7", kind: "work" }, { token: outsider.token, base: main })),
    [401, "unauthorized"],
  );
  assert.deepEqual(result(await release(mf, undefined, "issue:7", { token: outsider.token, base: main })), [
    401,
    "unauthorized",
  ]);
  // A lease with the same key in the outside channel is a different lease.
  assert.equal(
    (await take(mf, undefined, { key: "issue:7", kind: "work" }, { token: outsider.token, base: outside })).status,
    201,
  );
  const leases = (await listLeases(mf, undefined, { token: collaborator.token, base: main })).body.leases;
  assert.deepEqual(
    leases.map((lease) => [lease.key, lease.holder]),
    [["issue:7", "m5-worker-1"]],
  );
});
