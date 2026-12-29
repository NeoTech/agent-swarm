// Agent live state of issue #238 on in-memory SQLite with fake hibernated sockets; Cloudflare WebSocket Hibernation API and docs/protocol.md.
import assert from "node:assert/strict";
import { test } from "node:test";
import { ConsoleDesk } from "../dist/console_desk.js";
import { LeaseTable } from "../dist/lease_table.js";
import { MessageLog } from "../dist/log.js";
import { presence } from "../dist/presence.js";
import { TokenTable } from "../dist/token_table.js";
import { storage } from "./support/sqlite.mjs";

const NOW = Date.UTC(2026, 11, 2, 12);
const MIN = 60_000;
const HEARTBEAT = 5 * MIN;

/** A hibernated socket as socketState reads it. */
const socket = (agent, lastSeen, fields = {}) => ({
  readyState: WebSocket.OPEN,
  deserializeAttachment: () => ({
    agent,
    role: "worker",
    subscribed: true,
    token: null,
    expires: null,
    connectedAt: NOW - 60 * MIN,
    lastSeen,
    ...fields,
  }),
});

function fixture() {
  const store = storage();
  new TokenTable(store);
  new LeaseTable(store, {}, () => "unused");
  const desk = new ConsoleDesk(store, new MessageLog(store));
  // Activity events: a connect or a message is activity; a heartbeat is not (docs/console.md).
  desk.seen("busy", "worker", NOW - 2 * MIN, "connect");
  desk.seen("quiet", "worker", NOW - 45 * MIN, "connect");
  desk.seen("quiet", "worker", NOW - MIN); // heartbeat: Last seen only
  desk.seen("dead", "worker", NOW - 40 * MIN, "connect");
  desk.seen("dead", "worker", NOW - 2 * HEARTBEAT - MIN);
  desk.seen("stopped", "worker", NOW - 3 * MIN, "connect");
  desk.seen("stopped", "worker", NOW - 2 * MIN, "disconnect");
  desk.seen("old-record", "worker", NOW - 3 * 86_400_000, "message");
  desk.seen("gh-7", "worker", NOW - MIN, "connect");
  const sockets = [
    socket("busy", NOW - MIN),
    socket("quiet", NOW - MIN),
    // No heartbeat for two heartbeat intervals: the client is gone, the runtime has not closed the socket.
    socket("dead", NOW - 2 * HEARTBEAT),
    socket("gh-7", NOW - MIN),
    socket("gh-7", NOW - 2 * MIN),
    // A closed socket and an expired token do not count.
    { ...socket("stopped", NOW - MIN), readyState: WebSocket.CLOSED },
    socket("stopped", NOW - MIN, { expires: NOW }),
  ];
  return { desk, sockets };
}

test("the console snapshot gives each agent one live state from its live streams", () => {
  const { desk, sockets } = fixture();
  const agents = Object.fromEntries(
    desk
      .snapshot(0, sockets, NOW)
      .agents.map((agent) => [agent.agent_id, [agent.live_state, agent.streams, agent.connected]]),
  );
  assert.deepEqual(agents, {
    busy: ["live", 1, true],
    quiet: ["idle", 1, true],
    dead: ["gone", 0, false],
    stopped: ["gone", 0, false],
    "old-record": ["gone", 0, false],
    "gh-7": ["live", 2, true],
  });
});

test("presence gives each stream the same agent state as the console snapshot", async () => {
  const { desk, sockets } = fixture();
  const snapshot = new Map(desk.snapshot(0, sockets, NOW).agents.map((agent) => [agent.agent_id, agent.live_state]));
  const rows = (await presence(sockets, NOW, undefined, undefined, () => desk.activity.times(NOW)).json()).streams;
  assert.deepEqual(rows.map((row) => [row.agent_id, row.stale, row.state]).sort(), [
    ["busy", false, "live"],
    ["dead", true, "gone"],
    ["gh-7", false, "live"],
    ["gh-7", false, "live"],
    ["quiet", false, "idle"],
  ]);
  for (const row of rows) assert.equal(row.state, snapshot.get(row.agent_id), row.agent_id);
});

test("a stream turns dead at two heartbeat intervals and an agent turns idle at 30 minutes", () => {
  const { desk } = fixture();
  const state = (lastSeen, now, fields = {}) =>
    desk.snapshot(0, [socket("busy", lastSeen, fields)], now).agents.find((agent) => agent.agent_id === "busy")
      .live_state;
  assert.equal(state(NOW - 2 * HEARTBEAT + 1, NOW), "live");
  assert.equal(state(NOW - 2 * HEARTBEAT, NOW), "gone");
  // A legacy stream (before #63) has no time; it cannot be checked, so it counts as live.
  assert.equal(state(null, NOW, { connectedAt: null }), "live");
  // The connect of "busy" was at NOW - 2 min; the agent is idle 30 minutes later, while its stream stays alive.
  assert.equal(state(NOW + 27 * MIN, NOW + 28 * MIN - 1), "live");
  assert.equal(state(NOW + 27 * MIN, NOW + 28 * MIN), "idle");
});

test("a disconnect of a second stream is not activity: the agent with one live stream stays idle", async () => {
  const store = storage();
  new TokenTable(store);
  new LeaseTable(store, {}, () => "unused");
  const desk = new ConsoleDesk(store, new MessageLog(store));
  desk.seen("twin", "worker", NOW - 45 * MIN, "connect");
  desk.seen("twin", "worker", NOW - 44 * MIN, "connect");
  // The second stream closes now; the first stream stays open with a recent heartbeat.
  desk.seen("twin", "worker", NOW - MIN, "disconnect");
  const sockets = [socket("twin", NOW - MIN)];
  assert.equal(desk.activity.times(NOW).get("twin"), NOW - 44 * MIN);
  const [twin] = desk.snapshot(0, sockets, NOW).agents;
  assert.deepEqual([twin.agent_id, twin.live_state, twin.streams], ["twin", "idle", 1]);
  const rows = (await presence(sockets, NOW, undefined, undefined, () => desk.activity.times(NOW)).json()).streams;
  assert.deepEqual(
    rows.map((row) => row.state),
    ["idle"],
  );
});

test("a github-only lease holder is gone: it has no stream", () => {
  const store = storage();
  new TokenTable(store);
  new LeaseTable(store, {}, () => "unused");
  const desk = new ConsoleDesk(store, new MessageLog(store));
  store.sql.exec(
    "INSERT INTO leases (key, kind, holder, lease_id, modules, taken_ms, expires_ms) VALUES ('issue:1', 'work', 'github:octo', 'l1', '[]', ?, ?)",
    NOW - MIN,
    NOW + 60 * MIN,
  );
  const [holder] = desk.snapshot(0, [], NOW).agents;
  assert.deepEqual([holder.agent_id, holder.live_state, holder.streams], ["github:octo", "gone", 0]);
});
