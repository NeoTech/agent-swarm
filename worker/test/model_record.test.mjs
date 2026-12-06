// The model record, the endpoint state and the tally of local model agents (NeoTech/agent-swarm#355); local Miniflare only, no Cloudflare account, no model server.
import assert from "node:assert/strict";
import { test } from "node:test";
import { BASE, auth, heartbeat, next, release, startBroker, take } from "./support/broker.mjs";
import { ENDPOINT_REASONS, endpointDown, parseEndpoint, parseModel, parseTally } from "../dist/agent_model.js";

const LOCAL = { class: "local", id: "qwen3-35b-a3b", endpoint: "10.0.0.5:8000", endpoint_state: "up" };
const HOSTED = { class: "hosted", id: "claude-opus-5-5" };
const down = (reason) => ({ ...LOCAL, endpoint_state: "down", endpoint_reason: reason });

let channels = 0;
const channel = () => BASE.replace("NeoTech/Camcraft", `example/model-${++channels}`);
async function call(mf, base, path, agent, { method = "POST", body } = {}) {
  const response = await mf.dispatchFetch(`${base}/${path}`, {
    method,
    headers: { ...auth(agent), "Content-Type": "application/json" },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
  return { status: response.status, body: await response.json() };
}
const ready = (model) => ({ result: "ready", level: "full", ...(model === undefined ? {} : { model }) });
const preflight = (mf, base, agent, body) => call(mf, base, "preflight", agent, { body });
async function broker(t) {
  const mf = await startBroker();
  t.after(() => mf.dispose());
  return mf;
}

test("the model parser takes a hosted id, and a local id with host:port and its endpoint state", () => {
  assert.deepEqual(parseModel(HOSTED), {
    ok: true,
    value: { ...HOSTED, endpoint: null, endpoint_state: null, endpoint_reason: null },
  });
  assert.equal(parseModel(LOCAL).ok, true);
  for (const reason of ENDPOINT_REASONS) assert.equal(parseModel(down(reason)).ok, true, reason);
  // A model server with an API key that refuses the check (401/403) has its own reason (review of #362).
  assert.equal(parseModel(down("key refused")).ok, true);
  for (const endpoint of ["localhost:8000", "gpu-box.lan:1", "[::1]:65535", "192.168.1.20:8000"])
    assert.equal(parseEndpoint(endpoint).ok, true, endpoint);
  for (const bad of [
    null,
    [],
    { class: "remote", id: "x" },
    { class: "hosted", id: "" },
    { class: "hosted", id: "has space" },
    { ...HOSTED, endpoint: "10.0.0.5:8000" },
    { ...LOCAL, endpoint: undefined },
    { ...LOCAL, endpoint_state: undefined },
    { ...LOCAL, endpoint_reason: "timeout" },
    { ...LOCAL, endpoint_state: "down" },
    down("flaky"),
    { ...LOCAL, role: "worker" },
  ])
    assert.equal(parseModel(bad).ok, false, JSON.stringify(bad));
  for (const bad of ["10.0.0.5", "10.0.0.5:0", "10.0.0.5:65536", "http://10.0.0.5:8000", "10.0.0.5:8000/v1", ":80"])
    assert.equal(parseEndpoint(bad).ok, false, bad);
  assert.equal(endpointDown(parseModel(down("timeout")).value), "endpoint down: 10.0.0.5:8000 timeout");
  assert.equal(endpointDown(parseModel(LOCAL).value), null);
  assert.equal(endpointDown(null), null);
});

test("an endpoint with credentials in the URL is refused at registration and is not stored", async (t) => {
  const mf = await broker(t);
  const base = channel();
  for (const endpoint of ["user:secret@10.0.0.5:8000", "http://user:secret@10.0.0.5:8000", "key@gpu:8000"]) {
    assert.match(parseEndpoint(endpoint).refusal.message, /credentials/);
    const answer = await preflight(mf, base, "local-1", ready({ ...LOCAL, endpoint }));
    assert.equal(answer.status, 400, endpoint);
    assert.match(answer.body.error.message, /credentials/);
  }
  const models = await call(mf, base, "model", "reader-1:reader", { method: "GET" });
  assert.equal(models.status, 200);
  assert.deepEqual(models.body.agents, []);
  assert.doesNotMatch(JSON.stringify(models.body), /secret/);
});

test("a down endpoint gives WAIT (capacity NONE) with its reason; the next good report gives the level back", async (t) => {
  const mf = await broker(t);
  const base = channel();
  const held = await take(mf, "local-1", { key: "issue:7", kind: "work", modules: [] }, { base });
  assert.equal(held.status, 201);
  for (const reason of ENDPOINT_REASONS) {
    // The CLI sends WAIT, but the broker gives WAIT also for a READY with a down endpoint.
    const answer = await preflight(mf, base, "local-1", ready(down(reason)));
    assert.equal(answer.status, 200);
    assert.equal(answer.body.result, "wait");
    assert.equal(answer.body.line, `WAIT endpoint down: 10.0.0.5:8000 ${reason} retry=60`);
    assert.equal(answer.body.model.endpoint_reason, reason);
  }
  // The lease of the agent stays: a down endpoint releases nothing.
  const listed = await call(mf, base, "leases", "reader-1:reader", { method: "GET" });
  assert.deepEqual(
    listed.body.leases.map((l) => [l.key, l.holder]),
    [["issue:7", "local-1"]],
  );
  const back = await preflight(mf, base, "local-1", ready(LOCAL));
  assert.equal(back.body.line, "READY full");
  assert.equal(back.body.model.endpoint_state, "up");
});

test("coor who data: presence shows the model and the endpoint state of each stream", async (t) => {
  const mf = await broker(t);
  const base = channel();
  await preflight(mf, base, "local-1", ready(down("port closed")));
  const ws = (await mf.dispatchFetch(`${base}/stream`, { headers: { ...auth("local-1"), Upgrade: "websocket" } }))
    .webSocket;
  ws.accept();
  t.after(() => ws.close());
  const streams = (await call(mf, base, "presence", "reader-1:reader", { method: "GET" })).body.streams;
  const row = streams.find((s) => s.agent_id === "local-1");
  assert.equal(row.model.class, "local");
  assert.equal(row.model.endpoint_state, "down");
  assert.equal(row.model.endpoint_reason, "port closed");
});

/** The volatile fields of an answer: times, ids and nonces differ between two runs. */
function stable(value) {
  if (Array.isArray(value)) return value.map(stable);
  if (typeof value !== "object" || value === null) return value;
  return Object.fromEntries(
    Object.entries(value).map(([key, field]) => [
      key,
      (/(_id|_at|_until|_ms|^hard_limit|^seq|nonce)$/.test(key) ||
        (typeof field === "string" && /^\d{4}-\d{2}-\d{2}T/.test(field))) &&
      field !== null
        ? "x"
        : stable(field),
    ]),
  );
}

/** Each lease kind, the dispatcher, the heartbeat, the review and merge queues and the releases, as one agent. */
async function everyQueue(mf, base, agent) {
  const results = [];
  const keep = async (name, answer) => results.push([name, answer.status, stable(answer.body)]);
  for (const [key, kind, role] of [
    ["issue:1", "work", "worker"],
    ["issue:2", "research", "worker"],
    ["issue:3", "review", "worker"],
    ["issue:4", "fixup", "worker"],
    ["file:docs/a.md", "file", "worker"],
    ["review", "review", "worker"],
    ["coordinator:main", "coordinator", "coordinator"],
  ])
    await keep(
      `take ${kind} ${key}`,
      await take(mf, `${agent}:${role}`, { key, kind, modules: [], ...(key === "review" ? { pr: 3 } : {}) }, { base }),
    );
  await keep("next", await next(mf, agent, { candidates: [{ issue: 9, lane: "bug" }] }, { base }));
  await keep("heartbeat", await heartbeat(mf, agent, { base }));
  await keep("release review", await release(mf, agent, "review", { base }));
  const queue = (body) => call(mf, base, "queue", agent, { body });
  const head = "a".repeat(40);
  await keep("enqueue review", await queue({ op: "enqueue", kind: "review", pr: 5, head, base: "main", host: "h1" }));
  const slot = await queue({ op: "next", kind: "review", pr: 5, head, base: "main" });
  await keep("review slot", slot);
  await keep(
    "release review slot",
    await queue({ op: "release", kind: "review", pr: 5, head, base: "main", lease_id: slot.body.lease_id }),
  );
  await keep("enqueue merge", await queue({ op: "enqueue", kind: "merge", pr: 6, head, base: "main" }));
  await keep("merge lease", await queue({ op: "next", kind: "merge", base: "main" }));
  for (const key of ["issue:1", "issue:2", "issue:3", "issue:4", "file:docs/a.md", "issue:9"])
    await keep(`release ${key}`, await release(mf, agent, key, { base }));
  return results;
}

test("all roles: a local agent gets the same result as a hosted agent in each lease kind and queue", async (t) => {
  const mf = await broker(t);
  const runs = [];
  for (const model of [HOSTED, LOCAL]) {
    const base = channel();
    assert.equal((await preflight(mf, base, "agent-a", ready(model))).status, 200);
    runs.push(await everyQueue(mf, base, "agent-a"));
  }
  const [hosted, local] = runs;
  // Each step succeeds, so the comparison is not two equal refusals.
  for (const [name, status, body] of hosted)
    assert.ok(status >= 200 && status < 300, `${name}: ${JSON.stringify(body)}`);
  assert.deepEqual(local, hosted);
});

test("the tally counts each new lease by model and kind, and the recorded events by role", async (t) => {
  const mf = await broker(t);
  const base = channel();
  const record = (agent, body) => call(mf, base, "model", agent, { body });
  // No model record: the event has no model to count for.
  assert.equal((await record("local-1", { event: "pr", role: "worker" })).status, 409);
  await preflight(mf, base, "local-1", ready(LOCAL));
  await preflight(mf, base, "hosted-1", ready(HOSTED));
  assert.equal((await take(mf, "local-1", { key: "issue:1", kind: "work", modules: [] }, { base })).status, 201);
  // A renewal of the same lease is not a new task.
  assert.equal((await take(mf, "local-1", { key: "issue:1", kind: "work", modules: [] }, { base })).status, 200);
  assert.equal((await take(mf, "hosted-1", { key: "issue:2", kind: "review", modules: [] }, { base })).status, 201);
  assert.equal((await record("local-1", { event: "pr", role: "worker" })).status, 200);
  assert.equal((await record("local-1", { event: "finding", role: "worker", count: 3 })).status, 200);
  assert.equal((await record("hosted-1", { event: "contradicted", role: "reviewer" })).status, 200);
  for (const bad of [{ event: "pr" }, { event: "x", role: "worker" }, { event: "pr", role: "worker", count: 0 }])
    assert.equal((await record("local-1", bad)).status, 400, JSON.stringify(bad));
  const summary = (await call(mf, base, "model", "reader-1:reader", { method: "GET" })).body;
  const zero = { task: 0, pr: 0, finding: 0, rework: 0, contradicted: 0 };
  assert.deepEqual(summary.tally, [
    { model_id: "claude-opus-5-5", model_class: "hosted", role: "review", ...zero, task: 1 },
    { model_id: "claude-opus-5-5", model_class: "hosted", role: "reviewer", ...zero, contradicted: 1 },
    { model_id: "qwen3-35b-a3b", model_class: "local", role: "work", ...zero, task: 1 },
    { model_id: "qwen3-35b-a3b", model_class: "local", role: "worker", ...zero, pr: 1, finding: 3 },
  ]);
  assert.deepEqual(
    summary.agents.map((a) => [a.agent_id, a.class, a.id, a.endpoint]),
    [
      ["hosted-1", "hosted", "claude-opus-5-5", null],
      ["local-1", "local", "qwen3-35b-a3b", "10.0.0.5:8000"],
    ],
  );
  assert.deepEqual(parseTally({ event: "rework", role: "merger" }), {
    ok: true,
    value: { event: "rework", role: "merger", count: 1 },
  });
});
