// The rows that each busy route reads, with `rowsRead` of the Cloudflare Durable Objects SQLite storage API, on the store of NeoTech/agent-swarm#691; local Miniflare only.

import assert from "node:assert/strict";
import { test } from "node:test";
import { send } from "./support/broker.mjs";
import { oldActivity, oldEvents, oldHistory, oldHosts, oldUnread } from "./support/old_reads.mjs";
import { call, routes, snapshot, startStore } from "./support/rows_routes.mjs";
import { AGENTS, HOSTS, LIVE, agentName, hostBody } from "./support/rows_store.mjs";

/** The rows that one snapshot of this store read before #691. */
const OLD_SNAPSHOT = 269_796;

/**
 * The most rows that each route can read (docs/performance.md has the measured
 * numbers). A route that needs more reads a table again and again: fix the
 * read, or say in the pull request why the limit goes up.
 */
const LIMITS = {
  "console, first snapshot": OLD_SNAPSHOT / 20,
  "console, nothing new": 4500,
  "message to one agent": 100,
  "console, after a message to one agent": 4500,
  "message to all": 100,
  "console, after a message to all": 4500,
  presence: 700,
  "host post": 100,
  "host read": 450,
  "lease renew": 150,
  "lease take": 250,
  "lease release": 1000,
  "lease heartbeat": 150,
  "stream heartbeat": 150,
  "inbox read": 100,
  "build slot list": 600,
};

test("each busy route stays below its limit of rows read", async (t) => {
  const broker = await startStore(t);
  // The reads of the first alarm time of a new object are not part of a route.
  await call(broker.mf, "inbox", { agent: agentName(9) });
  const list = routes(broker);
  assert.deepEqual(
    list.map(([name]) => name),
    Object.keys(LIMITS),
  );
  for (const [name, work] of list) {
    const { read, statements } = await broker.measure(work);
    assert.ok(read > 0, `${name}: nothing was counted`);
    const top = statements.sort(([, a], [, b]) => b.read - a.read)[0];
    assert.ok(read <= LIMITS[name], `${name} read ${read} rows, limit ${LIMITS[name]}; most in: ${top[0]}`);
  }
  // The clean-up is not part of each read (the alarm runs it).
  const { statements } = await broker.measure(() => snapshot(broker.mf));
  assert.deepEqual(
    statements.map(([query]) => query).filter((query) => query.startsWith("DELETE FROM") && !query.includes("metric")),
    [],
  );
});

/** Compare a snapshot with the statements that the broker used before. */
async function sameAsBefore(broker, label) {
  const answer = await snapshot(broker.mf);
  const run = async (query, ...values) => (await broker.sql([query, ...values]))[0];
  assert.equal(answer.agents.length, AGENTS, label);
  for (const row of answer.agents) {
    const { unread, unread_more } = row;
    assert.deepEqual({ unread, unread_more }, await oldUnread(run, row.agent_id), `${label}: unread ${row.agent_id}`);
    assert.deepEqual(row.events, await oldEvents(run, row.agent_id), `${label}: events of ${row.agent_id}`);
  }
  assert.deepEqual(answer.activity, await oldActivity(run), label);
  const hosts = await oldHosts(run);
  assert.equal(hosts.length, HOSTS, label);
  assert.deepEqual(
    Object.keys(answer.host_history),
    hosts.map((row) => row.agent),
    label,
  );
  for (const { agent, at, body } of hosts) {
    const { host } = answer.agents.find((row) => row.agent_id === agent);
    assert.equal(host.at, new Date(at).toISOString(), label);
    assert.equal(host.load_1m, JSON.parse(body).load_1m, label);
    assert.deepEqual(answer.host_history[agent], await oldHistory(run, agent), `${label}: history of ${agent}`);
  }
  return answer;
}

test("a snapshot gives the same answer as the old statements, also after each kind of change", async (t) => {
  const broker = await startStore(t);
  const { mf } = broker;
  const first = await sameAsBefore(broker, "first");
  // The store has each kind of count: none, some and more than 100.
  const counts = first.agents.map((row) => (row.unread_more ? "more" : row.unread > 0 ? "some" : "none"));
  assert.deepEqual([...new Set(counts)].sort(), ["more", "none", "some"]);
  for (const [to, agent] of [
    ["agent-7", "agent-5"],
    ["all", "agent-5"],
    ["group:worker", "agent-6"],
    ["agent-199", "agent-199"],
  ])
    assert.equal((await send(mf, { to, body: "new" }, { agent })).status, 201);
  await call(mf, "host", { agent: "agent-5", body: hostBody(5, Date.now()) });
  await sameAsBefore(broker, "after messages");
  // One agent reads its inbox and changes its groups; one that never read starts to read.
  for (const agent of ["agent-3", "agent-199"]) {
    const { through } = await call(mf, "inbox?group=scout", { agent });
    await call(mf, "inbox", { agent, body: { through } });
  }
  const last = await sameAsBefore(broker, "after receipts");
  assert.equal(last.agents.find((row) => row.agent_id === "agent-3").unread, 0);
});

test("a viewer gets no profile field, also directly after a snapshot for a writer", async (t) => {
  const { mf } = await startStore(t);
  const full = await snapshot(mf, "operator");
  const view = await snapshot(mf, "observer");
  const again = await snapshot(mf, "operator");
  for (const field of ["owner", "contact", "tokens", "live_leases", "events", "profile_groups"]) {
    assert.ok(full.agents.every((row) => field in row) && again.agents.every((row) => field in row), field);
    assert.ok(
      view.agents.every((row) => !(field in row)),
      field,
    );
  }
  const plain = ({ agents }) => agents.map(({ agent_id, unread, token_state }) => ({ agent_id, unread, token_state }));
  assert.deepEqual(plain(view), plain(full));
  assert.equal(plain(view).filter((row) => row.token_state === "live").length, LIVE);
});
