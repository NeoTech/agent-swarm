// Test support of NeoTech/agent-swarm#691: the statements that the broker used before the change, as the reference for the same answer; SQLite docs. `run(query, ...values)` gives the rows, now or as a promise.

const UNREAD =
  "SELECT COUNT(*) AS n FROM (SELECT seq FROM messages WHERE recipient = ? AND seq > ? AND kind IN ('msg', 'command') AND sender != ? LIMIT 101)";

/** The old unread count of one agent: at most 100, and a mark for more. */
export async function oldUnread(run, agent) {
  const [receipt] = await run("SELECT read_seq, groups_json FROM inbox_receipts WHERE agent = ?", agent);
  const groups = JSON.parse(receipt?.groups_json ?? "[]");
  let unread = 0;
  for (const name of [agent, "all", ...groups.map((group) => `group:${group}`)])
    unread += (await run(UNREAD, name, receipt?.read_seq ?? 0, agent))[0].n;
  return { unread: Math.min(unread, 100), unread_more: unread > 100 };
}

/** The old event list of the profile of one agent. */
export const oldEvents = (run, agent) =>
  run("SELECT event, ts FROM console_activity WHERE agent = ? ORDER BY seq DESC LIMIT 10", agent);

/** The old activity list of the snapshot. */
export const oldActivity = (run) => run("SELECT * FROM console_activity ORDER BY seq DESC LIMIT 100");

/** The old newest activity time of each agent. */
export const oldTimes = (run) =>
  run("SELECT agent, MAX(ts) AS ts FROM console_activity WHERE event != 'disconnect' GROUP BY agent ORDER BY agent");

/** The old newest host snapshot of each agent. */
export const oldHosts = (run) =>
  run(
    "SELECT agent, at, body FROM host_snapshots h WHERE id = (SELECT id FROM host_snapshots WHERE agent = h.agent ORDER BY at DESC, id DESC LIMIT 1) ORDER BY agent LIMIT 512",
  );

/** The old host history of one agent. */
export const oldHistory = async (run, agent) =>
  (await run("SELECT at, body FROM host_snapshots WHERE agent = ? ORDER BY at ASC, id ASC", agent)).map((row) => {
    const body = JSON.parse(row.body);
    return {
      at: new Date(row.at).toISOString(),
      load_1m: body.load_1m,
      memory_free_mb: body.memory_free_mb,
      usage_percent: body.usage?.percent ?? null,
    };
  });
