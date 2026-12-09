// A loop session start and the console marks of NeoTech/agent-swarm#357; local workerd and the web console stubs only.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { BASE, auth, startBroker } from "./support/broker.mjs";
import { browser } from "./helpers/web_console_browser.mjs";
import { descendants } from "./support/fake_dom.mjs";

const status = (mf, agent, body) =>
  mf.dispatchFetch(`${BASE}/status`, {
    method: "POST",
    headers: { ...auth(agent), "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
const password = randomBytes(32).toString("hex");
const viewer = `viewer:${createHash("sha256").update(password).digest("hex")}`;
const consoleAgent = async (mf, agent) => {
  const headers = { Authorization: `Basic ${Buffer.from(`viewer:${password}`).toString("base64")}` };
  const snapshot = await (
    await mf.dispatchFetch(`${BASE.replace("http:", "https:")}/console?after=0`, { headers })
  ).json();
  return snapshot.agents.find((a) => a.agent_id === agent);
};

test("a session start replaces the WAIT note of an earlier preflight, and a repeat keeps one fresh session status", async (t) => {
  const mf = await startBroker({ bindings: { COOR_WEB_CONSOLE_VIEW: viewer } });
  t.after(() => mf.dispose());
  await status(mf, "worker-one", { state: "waiting", text: "preflight WAIT: usage: Current week (all models) 97%" });
  let agent = await consoleAgent(mf, "worker-one");
  assert.equal(agent.status.state, "waiting");
  const body = { state: "session", text: "session 20261206T151024Z (grok)" };
  assert.equal((await status(mf, "worker-one", body)).status, 200);
  agent = await consoleAgent(mf, "worker-one");
  assert.deepEqual([agent.status.state, agent.status.text], ["session", body.text]);
  // The loop sends the same body again while the session runs.
  assert.equal((await status(mf, "worker-one", body)).status, 200);
  agent = await consoleAgent(mf, "worker-one");
  assert.deepEqual([agent.status.state, agent.status.text, agent.status.stale], ["session", body.text, false]);
});

const hour = 3_600_000;
const now = Date.parse("2026-01-01T12:00:00Z");
const lease = { key: "issue:7", holder: "one", kind: "work", taken_ms: now - 6 * hour, expires_ms: now + hour };
const snapshotWith = (status) => async () => ({
  ok: true,
  json: async () => ({
    agents: [{ agent_id: "one", role: "worker", last_seen: "2026-01-01T11:59:00Z", live_state: "live", status }],
    leases: [lease],
    messages: [],
    last_seq: 0,
    broker_time: now,
  }),
});

test("the web console shows no age mark on a lease of a holder in a fresh session", async () => {
  const since = new Date(now - hour).toISOString();
  const marked = async (state) => {
    const ui = await browser({ channels: ["example/repo"], now, snapshot: snapshotWith(state) });
    await ui.settle();
    return descendants(ui.el("fleet")).some((node) => String(node.className).includes("lease-age-red"));
  };
  assert.equal(await marked({ state: "waiting", since, stale: false }), true);
  assert.equal(await marked({ state: "session", since, stale: true }), true);
  assert.equal(await marked({ state: "session", since, stale: false }), false);
  // Issue #387: a stalled session is not work in progress: the lease keeps its age mark.
  assert.equal(await marked({ state: "session", since, stale: false, stalled: true, progress_at: since }), true);
  assert.equal(await marked({ state: "session", since, stale: false, stalled: false, progress_at: since }), false);
});

test("the leases section drops the age mark when the holder starts a session, with no other change", async () => {
  const since = new Date(now - hour).toISOString();
  let current = { state: "waiting", since, stale: false };
  const ui = await browser({ channels: ["example/repo"], now, snapshot: async () => snapshotWith(current)() });
  await ui.settle();
  const marked = () => descendants(ui.el("leases")).some((node) => String(node.className).includes("lease-age-red"));
  assert.equal(marked(), true);
  current = { state: "session", since, stale: false };
  await ui.intervals.find((entry) => entry.ms === 5000).fn();
  await ui.settle();
  assert.equal(marked(), false);
});
