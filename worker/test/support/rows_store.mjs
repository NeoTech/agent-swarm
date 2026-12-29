// Test support of NeoTech/agent-swarm#691: the store of the issue (200 agents, 64 live, 60 with host snapshots, 20,000 messages) as SQL statements for the Cloudflare Durable Objects SQLite storage.

export const AGENTS = 200;
export const LIVE = 64;
export const HOSTS = 60;
export const MESSAGES = 20_000;
const DAY = 86_400_000;
const MINUTE = 60_000;

/** `agent-1` to `agent-64` are live. The others are gone. */
export const agentName = (n) => `agent-${n}`;

const count = (n) => `WITH RECURSIVE c(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM c WHERE i < ${n})`;

/** The body of a host snapshot, as the broker stores it. */
export const hostBody = (n, now) => ({
  host: `host-${n % 12}`,
  measured_at: new Date(now).toISOString(),
  load_1m: 1.5,
  cores: 8,
  memory_free_mb: 16_000,
  disk_free_mb: 90_000,
  builds: 1,
  build_limit: 4,
  free_builds: 3,
  runner: "idle",
  usage: null,
  windows: null,
  capacity: "full",
  endpoint: null,
  reply_to: null,
});

/**
 * The statements that fill an empty channel. Each time is `now` or earlier.
 * Of ten messages, five are lease messages to `all`, two are events to one
 * agent, one is a text to `all` and two are texts to one agent. A live agent
 * read almost all of them. Of the agents that are gone, one half never read
 * the inbox and the other half stopped at some point.
 */
export function storeStatements(now) {
  const lease = JSON.stringify({
    key: "issue:1",
    kind: "work",
    holder: "agent-1",
    lease_id: "AAAAAAAAAAAAAAAA",
    action: "take",
    modules: [],
    taken_at: new Date(now - DAY).toISOString(),
    expires_at: new Date(now).toISOString(),
  });
  return [
    [
      `${count(AGENTS)} INSERT INTO console_agents SELECT 'agent-' || i, 'worker', CASE WHEN i <= ${LIVE} THEN ? - i ELSE ? - i * 3600000 END FROM c`,
      now - MINUTE,
      now,
    ],
    [
      `${count(AGENTS * 2)} INSERT INTO tokens (id, hash, agent, role, issued_ms, expires_ms, issued_by, rate, body_bytes, streams, leases) SELECT 'token' || i, 'none', 'agent-' || (1 + (i - 1) % ${AGENTS}), 'worker', ? + i, CASE WHEN i <= ${LIVE} THEN ? ELSE ? END, 'test', 60, 16384, 4, 8 FROM c`,
      now - 13 * DAY,
      now + DAY,
      now - DAY,
    ],
    [
      `${count(MESSAGES)} INSERT INTO messages (seq, ts_ms, sender, recipient, body, nonce, kind, extra, kind_v) SELECT i, ? + i * 60000, 'agent-' || (1 + i * 13 % ${AGENTS}), CASE WHEN i % 10 < 5 OR i % 10 = 7 THEN 'all' ELSE 'agent-' || (1 + i / 10 * 7 % ${AGENTS}) END, 'message ' || i, 'seed-nonce-' || i, CASE WHEN i % 10 < 5 THEN 'lease' WHEN i % 10 < 7 THEN 'event' ELSE 'msg' END, CASE WHEN i % 10 < 5 THEN ? WHEN i % 10 < 7 THEN 'overlap' END, 1 FROM c`,
      now - 13.95 * DAY,
      lease,
    ],
    ["INSERT INTO meta (key, txt) VALUES ('channel', 'NeoTech/Camcraft') ON CONFLICT(key) DO NOTHING"],
    ...[
      ["last_seq", MESSAGES],
      ["last_ts", now - MINUTE],
    ].map(([key, value]) => [
      "INSERT INTO meta (key, num) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET num = excluded.num",
      key,
      value,
    ]),
    [
      `${count(AGENTS)} INSERT INTO inbox_receipts SELECT 'agent-' || i, ${MESSAGES}, CASE WHEN i <= ${LIVE} THEN ${MESSAGES} - i ELSE i * 50 END, '["worker"]' FROM c WHERE i <= ${LIVE} OR i % 2 = 0`,
    ],
    [
      `${count(1000)} INSERT INTO console_activity (agent, event, ts) SELECT 'agent-' || (1 + i % ${LIVE}), CASE WHEN i % 5 = 0 THEN 'disconnect' ELSE 'message' END, ? + i * 60000 FROM c`,
      now - 1001 * MINUTE,
    ],
    [
      `${count(HOSTS * 24)} INSERT INTO host_snapshots (agent, at, body) SELECT 'agent-' || (1 + i % ${HOSTS}), ? + i * 1000, json_set(?, '$.host', 'host-' || (i % ${HOSTS} % 12), '$.load_1m', i % 7) FROM c`,
      now - HOSTS * 24 * 1000,
      JSON.stringify(hostBody(1, now)),
    ],
    [
      `${count(LIVE)} INSERT INTO leases (key, kind, holder, lease_id, modules, pr, taken_ms, expires_ms) SELECT 'issue:' || i, 'work', 'agent-' || i, 'LEASE' || i, '[]', NULL, ? + i, ? FROM c`,
      now - 60 * MINUTE,
      now + 20 * MINUTE,
    ],
    [
      `${count(LIVE)} INSERT INTO agent_status (agent, state, set_ms) SELECT 'agent-' || i, 'session', ? FROM c`,
      now - MINUTE,
    ],
    [
      `${count(AGENTS)} INSERT INTO preflight_status SELECT 'agent-' || i, ?, ? FROM c`,
      JSON.stringify({ result: "ready", level: "full", reason: null, retry: null, at: new Date(now).toISOString() }),
      now - MINUTE,
    ],
    [`${count(AGENTS)} INSERT INTO client_versions SELECT 'agent-' || i, '0.1.27' FROM c`],
    [
      `${count(300)} INSERT INTO lease_cycles SELECT 'issue:' || (1000 + i % 150), 'agent-' || (1 + i % ${LIVE}), ? + i * 1000, ? + i * 1000 + 600000, NULL FROM c`,
      now - 120 * MINUTE,
      now - 120 * MINUTE,
    ],
  ];
}
