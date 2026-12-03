// Agent status route and console field of NeoTech/agent-swarm#268; local workerd only, broker clock rules of docs/protocol.md.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { BASE, auth, send, startBroker } from "./support/broker.mjs";
import { STATUS_STALE_MS, parseStatusInput, statusView } from "../dist/agent_status.js";

const status = (mf, agent, body, { method = "POST", query = "" } = {}) =>
  mf.dispatchFetch(`${BASE}/status${query}`, {
    method,
    headers: { ...auth(agent), "Content-Type": "application/json" },
    ...(body === undefined ? {} : { body: typeof body === "string" ? body : JSON.stringify(body) }),
  });
// The read-only web console login of a local test; the password is new for each run.
const password = randomBytes(32).toString("hex");
const viewer = `viewer:${createHash("sha256").update(password).digest("hex")}`;
const start = () => startBroker({ bindings: { COOR_WEB_CONSOLE_VIEW: viewer } });
const consoleAgent = async (mf, agent) => {
  const headers = { Authorization: `Basic ${Buffer.from(`viewer:${password}`).toString("base64")}` };
  const snapshot = await (
    await mf.dispatchFetch(`${BASE.replace("http:", "https:")}/console?after=0`, { headers })
  ).json();
  return snapshot.agents.find((a) => a.agent_id === agent);
};

test("each state is stored for the agent of the token and shows in the console snapshot", async (t) => {
  const mf = await start();
  t.after(() => mf.dispose());
  for (const state of ["session", "sleeping", "limited", "stopped", "waiting", "ready"]) {
    const answer = await status(mf, "worker-one", { state, text: `${state} text` });
    assert.equal(answer.status, 200, state);
    const agent = await consoleAgent(mf, "worker-one");
    assert.equal(agent.status.state, state);
    assert.equal(agent.status.text, `${state} text`);
    assert.equal(agent.status.stale, false);
    assert.ok(Date.parse(agent.status.since) > 0);
  }
  // The status has no agent field: an agent cannot set the status of a different agent.
  assert.equal((await status(mf, "worker-one", { state: "session", agent_id: "worker-two" })).status, 400);
  assert.equal(await consoleAgent(mf, "worker-two"), undefined);
});

test("the last result stays until a new one, and until shows as a time", async (t) => {
  const mf = await start();
  t.after(() => mf.dispose());
  const until = new Date(Date.now() + 3_600_000).toISOString();
  await status(mf, "worker-one", { state: "session", last_result: "RESULT: IDLE build slots full" });
  await status(mf, "worker-one", { state: "limited", until });
  let agent = await consoleAgent(mf, "worker-one");
  assert.equal(agent.status.state, "limited");
  assert.equal(agent.status.until, until);
  assert.equal(agent.status.text, null);
  assert.equal(agent.status.last_result, "RESULT: IDLE build slots full");
  await status(mf, "worker-one", { state: "session", last_result: "RESULT: DONE draft PR #5333" });
  agent = await consoleAgent(mf, "worker-one");
  assert.equal(agent.status.last_result, "RESULT: DONE draft PR #5333");
  assert.equal(agent.status.until, null);
});

test("a clear with only=stopped clears a HOLD and keeps a different state", async (t) => {
  const mf = await start();
  t.after(() => mf.dispose());
  await status(mf, "worker-one", { state: "stopped", text: "HOLD from coordinator", last_result: "RESULT: DONE" });
  let answer = await (await status(mf, "worker-one", undefined, { method: "DELETE", query: "?only=stopped" })).json();
  assert.equal(answer.cleared, true);
  assert.equal(answer.status.state, null);
  assert.equal(answer.status.last_result, "RESULT: DONE");
  await status(mf, "worker-one", { state: "session" });
  answer = await (await status(mf, "worker-one", undefined, { method: "DELETE", query: "?only=stopped" })).json();
  assert.equal(answer.cleared, false);
  assert.equal((await consoleAgent(mf, "worker-one")).status.state, "session");
  assert.equal((await status(mf, "worker-one", undefined, { method: "DELETE" })).status, 200);
  assert.equal((await consoleAgent(mf, "worker-one")).status.state, null);
  assert.equal((await status(mf, "worker-one", undefined, { method: "DELETE", query: "?only=nap" })).status, 400);
  assert.equal((await status(mf, "worker-one", undefined, { method: "DELETE", query: "?x=1" })).status, 400);
});

test("an old client that never sets a status has a null status and the console works", async (t) => {
  const mf = await start();
  t.after(() => mf.dispose());
  assert.equal((await send(mf, { to: "all", body: "hello" }, { agent: "old-client" })).status, 201);
  const agent = await consoleAgent(mf, "old-client");
  assert.equal(agent.status, null);
});

test("degenerate status input gets a clean 400 and stores nothing", async (t) => {
  const mf = await start();
  t.after(() => mf.dispose());
  const bad = [
    "not json",
    [],
    { state: "dreaming" },
    { state: "session", text: "two\nlines" },
    { state: "session", text: "x".repeat(201) },
    { state: "session", text: "" },
    { state: "session", until: "tomorrow" },
    { state: "session", until: "2026-12-03T10:00:00" },
    { state: "session", until: new Date(Date.now() + 40 * 86_400_000).toISOString() },
    { state: "session", last_result: "coor1.0123456789abcdef." + "a".repeat(43) },
  ];
  for (const body of bad) assert.equal((await status(mf, "worker-one", body)).status, 400, JSON.stringify(body));
  assert.equal((await status(mf, "worker-one", { state: "session" }, { query: "?x=1" })).status, 400);
  assert.equal((await status(mf, "worker-one", undefined, { method: "GET" })).status, 405);
  assert.equal((await status(mf, "worker-one", "x".repeat(4096))).status, 413);
  assert.equal(await consoleAgent(mf, "worker-one"), undefined);
});

test("a reader can set its status; a console session and the narrow roles cannot", async (t) => {
  const mf = await start();
  t.after(() => mf.dispose());
  assert.equal((await status(mf, "reader-one:reader", { state: "session" })).status, 200);
  for (const role of ["console", "channel-admin", "bridge", "ci-reporter"])
    assert.equal((await status(mf, `x-${role}:${role}`, { state: "session" })).status, 403, role);
});

test("the stale rule uses the until time, else the 4-hour limit of the broker clock", () => {
  const now = Date.parse("2026-12-03T10:00:00Z");
  const row = (fields) => ({ state: "session", set_ms: now - 60_000, until_ms: null, ...fields });
  assert.equal(statusView(row({}), now).stale, false);
  assert.equal(statusView(row({ set_ms: now - STATUS_STALE_MS - 1 }), now).stale, true);
  assert.equal(statusView(row({ state: "limited", until_ms: now - 1 }), now).stale, true);
  assert.equal(statusView(row({ state: "limited", until_ms: now + 1 }), now).stale, false);
  // A future until time wins over the 4-hour limit (a 5-hour usage limit is not stale).
  assert.equal(statusView(row({ state: "limited", set_ms: now - STATUS_STALE_MS - 1, until_ms: now + 1 }), now).stale, false);
  // A cleared state keeps its last result and is never stale.
  assert.equal(statusView(row({ state: null, set_ms: 0, last_result: "RESULT: DONE" }), now).stale, false);
  assert.equal(parseStatusInput({ state: "limited", until: "2026-12-03T01:22:00-08:00" }, now).ok, true);
});
