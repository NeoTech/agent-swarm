// The stalled session rule of NeoTech/agent-swarm#387: a watched session with no progress; broker clock only. Local workerd only.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { BASE, auth, openStream, startBroker } from "./support/broker.mjs";
import { presence } from "../dist/presence.js";
import { AgentStatus, DEFAULT_STALL_MIN, parseStatusInput, statusView } from "../dist/agent_status.js";

const MIN = 60_000;
const SET = Date.parse("2026-12-03T09:00:00Z");
const row = (extra) => ({
  agent: "w",
  state: "session",
  until_ms: null,
  text: null,
  last_result: null,
  set_ms: SET,
  stall_min: 20,
  progress_ms: null,
  ...extra,
});

test("the stall rule: fresh, near the limit, over it, no watch file and limit 0", () => {
  const view = (extra, minutes) => statusView(row(extra), SET + minutes * MIN);
  assert.equal(view({}, 5).stalled, false, "fresh");
  assert.equal(view({}, 19).stalled, false, "near the limit");
  assert.equal(statusView(row({}), SET + 20 * MIN).stalled, false, "exactly at the limit");
  assert.equal(statusView(row({}), SET + 20 * MIN + 1).stalled, true, "over the limit");
  assert.equal(view({ stall_min: null }, 120).stalled, false, "no watch file");
  assert.equal(view({ stall_min: null }, 120).progress_at, null);
  assert.equal(view({ stall_min: 0 }, 120).stalled, false, "limit 0 is off");
  assert.equal(view({ state: "sleeping" }, 120).stalled, false, "only a session stalls");
  assert.equal(view({ state: null, stall_min: null }, 120).stalled, false, "a cleared state");
  // A reported progress moves the baseline; an old report never moves it before the set time.
  assert.equal(view({ progress_ms: SET + 30 * MIN }, 45).stalled, false);
  assert.equal(view({ progress_ms: SET + 30 * MIN }, 51).stalled, true);
  assert.equal(view({ progress_ms: SET - 60 * MIN }, 5).stalled, false);
  assert.equal(view({ progress_ms: SET + 30 * MIN }, 45).progress_at, new Date(SET + 30 * MIN).toISOString());
});

test("the status body: watch and stall_min, progress and their refusals", () => {
  const set = (body) => parseStatusInput(body, SET);
  assert.equal(set({ state: "session", watch: true }).value.stall_min, DEFAULT_STALL_MIN);
  assert.equal(set({ state: "session", watch: true, stall_min: 0 }).value.stall_min, 0);
  assert.equal(set({ state: "session" }).value.stall_min, null);
  for (const bad of [
    { state: "session", watch: "yes" },
    { state: "sleeping", watch: true },
    { state: "session", stall_min: 5 },
    { state: "session", watch: true, stall_min: -1 },
    { state: "session", watch: true, stall_min: 1 },
    { state: "session", watch: true, stall_min: 4 },
    { state: "session", watch: true, stall_min: 1441 },
    { state: "session", watch: true, stall_min: 1.5 },
  ])
    assert.equal(set(bad).ok, false, JSON.stringify(bad));
  assert.equal(set({ op: "progress", age_s: 0 }).ok, true);
  for (const bad of [
    { op: "progress" },
    { op: "progress", age_s: -1 },
    { op: "progress", age_s: 86401 },
    { op: "progress", age_s: "5" },
    { op: "progress", age_s: 5, extra: 1 },
  ])
    assert.equal(set(bad).ok, false, JSON.stringify(bad));
});

const post = (mf, agent, body) =>
  mf.dispatchFetch(`${BASE}/status`, {
    method: "POST",
    headers: { ...auth(agent), "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
const password = randomBytes(32).toString("hex");
const viewer = `viewer:${createHash("sha256").update(password).digest("hex")}`;
const agentView = async (mf, agent) => {
  const headers = { Authorization: `Basic ${Buffer.from(`viewer:${password}`).toString("base64")}` };
  const snapshot = await (
    await mf.dispatchFetch(`${BASE.replace("http:", "https:")}/console?after=0`, { headers })
  ).json();
  return snapshot.agents.find((a) => a.agent_id === agent);
};

test("a progress report applies to a watched session only, and the console shows progress_at", async (t) => {
  const mf = await startBroker({ bindings: { COOR_WEB_CONSOLE_VIEW: viewer } });
  t.after(() => mf.dispose());
  // No status yet, and a session without a watch: nothing to apply.
  assert.equal((await (await post(mf, "worker-one", { op: "progress", age_s: 5 })).json()).applied, false);
  await post(mf, "worker-one", { state: "session" });
  assert.equal((await (await post(mf, "worker-one", { op: "progress", age_s: 5 })).json()).applied, false);
  assert.equal((await agentView(mf, "worker-one")).status.progress_at, null);
  // A watched session: the progress is the broker time minus the age.
  await post(mf, "worker-one", { state: "session", watch: true });
  const first = (await agentView(mf, "worker-one")).status;
  assert.equal(first.progress_at, first.since, "without a report the set time is the progress time");
  await new Promise((resolve) => setTimeout(resolve, 30));
  const answer = await (await post(mf, "worker-one", { op: "progress", age_s: 0 })).json();
  assert.equal(answer.applied, true);
  const status = (await agentView(mf, "worker-one")).status;
  assert.equal(status.stalled, false);
  assert.ok(Date.parse(status.progress_at) > Date.parse(status.since));
  // An older report cannot move the progress back, and a new set clears it.
  await post(mf, "worker-one", { op: "progress", age_s: 3000 });
  assert.equal((await agentView(mf, "worker-one")).status.progress_at, status.progress_at);
  await post(mf, "worker-one", { state: "sleeping" });
  assert.equal((await (await post(mf, "worker-one", { op: "progress", age_s: 1 })).json()).applied, false);
  assert.equal((await post(mf, "worker-one", { op: "progress", age_s: -5 })).status, 400);
});

test("presence has the stalled field; a limit of 0 never stalls", async (t) => {
  const mf = await startBroker({ bindings: { COOR_WEB_CONSOLE_VIEW: viewer } });
  t.after(() => mf.dispose());
  await openStream(mf, { agent: "worker-one" });
  await post(mf, "worker-one", { state: "session", watch: true, stall_min: 0 });
  const answer = await mf.dispatchFetch(`${BASE}/presence`, { headers: auth("worker-one") });
  assert.equal(answer.status, 200);
  const { streams } = await answer.json();
  assert.equal(streams.length, 1, "the open stream is in the presence");
  for (const stream of streams) assert.equal(stream.stalled, false);
});

test("presence gives stalled true only for an agent in the stalled set", async () => {
  const now = Date.parse("2026-12-03T10:00:00Z");
  const base = { role: "worker", subscribed: true, token: null, expires: null };
  const socket = (agent) => ({
    readyState: WebSocket.OPEN,
    deserializeAttachment: () => ({ ...base, agent, connectedAt: now, lastSeen: now }),
  });
  const body = await presence(
    [socket("hung"), socket("fine")],
    now,
    undefined,
    undefined,
    undefined,
    undefined,
    undefined,
    () => new Set(["hung"]),
  ).json();
  assert.deepEqual(body.streams.map((row) => [row.agent_id, row.stalled]).sort(), [
    ["fine", false],
    ["hung", true],
  ]);
});

test("AgentStatus.stalled returns the agents whose watched session passed the limit", () => {
  const rows = [
    row({ agent: "hung" }),
    row({ agent: "fresh", set_ms: SET + 25 * MIN }),
    row({ agent: "unwatched", stall_min: null }),
    row({ agent: "off", stall_min: 0 }),
  ];
  const storage = {
    sql: {
      exec: (text) => ({
        toArray: () =>
          text.startsWith("PRAGMA")
            ? [{ name: "stall_min" }, { name: "progress_ms" }]
            : text.startsWith("SELECT")
              ? rows
              : [],
      }),
    },
  };
  assert.deepEqual([...new AgentStatus(storage).stalled(SET + 30 * MIN)], ["hung"]);
});
