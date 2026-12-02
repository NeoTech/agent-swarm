// The narrow `ci-reporter` token and the red-main hold over HTTP (NeoTech/agent-swarm#190), in local workerd through Miniflare. Each secret and each token is made in the test run. No Cloudflare account and no GitHub.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { replay, send } from "./support/broker.mjs";
import { issueToken, startTokenBroker, tokenCall } from "./support/tokens.mjs";

const HEAD = "c".repeat(40);
const PR_HEAD = "a".repeat(40);
let broker;
let count = 0;
before(async () => {
  broker = await startTokenBroker();
});
after(async () => {
  await broker?.mf.dispose();
});
const channel = (name) => `http://localhost/v1/channels/example/${name}-${++count}`;

async function call(base, path, token, { method = "POST", body } = {}) {
  const res = await broker.mf.dispatchFetch(`${base}/${path}`, {
    method,
    headers: {
      Authorization: `Bearer ${token}`,
      ...(body === undefined ? {} : { "Content-Type": "application/json" }),
    },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
  return { status: res.status, body: await res.json().catch(() => null) };
}
const queue = (base, token, body) => call(base, "queue", token, { body });
const report = (base, token, result, run) =>
  queue(base, token, { op: "main_result", kind: "merge", base: "main", head: HEAD, run, result });

test("a ci-reporter token reports the result of main and can do nothing else", async () => {
  const base = channel("ci");
  const ci = await issueToken(broker.mf, broker.secret, "ci-main", "ci-reporter", {}, { base });
  assert.equal(ci.role, "ci-reporter");
  assert.deepEqual([ci.limits.messages_per_minute, ci.limits.streams, ci.limits.leases], [0, 0, 0]);
  const red = await report(base, ci.token, "red", 12);
  assert.equal(red.status, 200, JSON.stringify(red.body));
  assert.equal(red.body.hold, true);
  const identity = await call(base, "identity", ci.token, { method: "GET" });
  assert.equal(identity.status, 200);
  assert.equal(identity.body.role, "ci-reporter");
  const refused = [
    await queue(base, ci.token, { op: "list", kind: "merge" }),
    await queue(base, ci.token, { op: "hold", kind: "merge", hold: false, reason: "lift" }),
    await queue(base, ci.token, { op: "main_clear", kind: "merge", base: "main", reason: "lift" }),
    await queue(base, ci.token, { op: "enqueue", kind: "merge", pr: 1, head: PR_HEAD, base: "main" }),
    await replay(broker.mf, "", { token: ci.token, base }),
    await send(broker.mf, { to: "all", body: "hi" }, { token: ci.token, base }),
    await call(base, "leases", ci.token, { method: "GET" }),
    await tokenCall(broker.mf, ci.token, { method: "GET", base }),
  ];
  for (const answer of refused) assert.equal(answer.status, 403, JSON.stringify(answer.body));
  const stream = await broker.mf.dispatchFetch(`${base}/stream`, {
    headers: { Authorization: `Bearer ${ci.token}`, Upgrade: "websocket" },
  });
  stream.webSocket?.accept();
  stream.webSocket?.close(1000, "done");
  assert.equal(stream.status, 403, "a ci-reporter cannot stream");
  assert.ok(!broker.console().includes(ci.token), "the token is in no log line");
});

test("a worker cannot report; an admin token clears the red hold; a channel-admin cannot issue a ci-reporter", async () => {
  const base = channel("roles");
  const ci = await issueToken(broker.mf, broker.secret, "ci-main", "ci-reporter", {}, { base });
  const worker = await issueToken(broker.mf, broker.secret, "agent-w", "worker", {}, { base });
  const admin = await issueToken(broker.mf, broker.secret, "boss", "admin", {}, { base });
  const lead = await issueToken(broker.mf, broker.secret, "lead", "channel-admin", {}, { base });
  assert.equal((await report(base, worker.token, "red", 1)).status, 403);
  const issued = await tokenCall(broker.mf, lead.token, { body: { agent: "ci-two", role: "ci-reporter" }, base });
  assert.deepEqual([issued.status, issued.body.error.code], [403, "forbidden"]);
  assert.equal((await report(base, ci.token, "red", 2)).status, 200);
  const enqueue = { op: "enqueue", kind: "merge", pr: 4, head: PR_HEAD, base: "main" };
  assert.equal((await queue(base, worker.token, enqueue)).status, 201);
  const held = await queue(base, worker.token, { op: "next", kind: "merge", base: "main" });
  assert.deepEqual([held.status, held.body.error.code], [409, "merge_hold"]);
  const listed = await queue(base, worker.token, { op: "list", kind: "merge" });
  assert.equal(listed.body.main[0].hold, true);
  const clear = { op: "main_clear", kind: "merge", base: "main", reason: "runner was down" };
  assert.equal((await queue(base, worker.token, clear)).status, 403);
  assert.equal((await queue(base, lead.token, clear)).status, 403);
  assert.equal((await queue(base, admin.token, clear)).status, 200);
  assert.equal((await queue(base, worker.token, { op: "next", kind: "merge", base: "main" })).status, 201);
  const audit = await call(base, "audit?op=merge_hold", admin.token, { method: "GET" });
  assert.equal(audit.status, 200);
  assert.ok(JSON.stringify(audit.body).includes("runner was down"));
});
