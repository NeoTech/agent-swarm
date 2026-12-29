// The console snapshot (docs/console.md): agents, leases, messages, the process version and the host history. Moved out of console_desk.ts for the 400-line limit (NeoTech/agent-swarm#517).

import type { ConsoleDesk } from "./console_desk.js";
import { liveClients, livePins, liveState, liveStreams } from "./live_state.js";
import type { HostView } from "./host_snapshot.js";
import type { LogStorage } from "./log.js";
import { PROFILE_EVENTS, Profiles } from "./profiles.js";
import { RETENTION_MS } from "./protocol.js";

/**
 * The live leases of the snapshot, oldest first. The columns are named, so a
 * new column stays out until a change here adds it (#652). `pick` is the retry
 * key of the holder and is never in an answer.
 */
function snapshotLeases(sql: LogStorage["sql"], now: number): Record<string, unknown>[] {
  return sql
    .exec(
      "SELECT key, kind, holder, lease_id, modules, pr, taken_ms, expires_ms, hard_ms, lane, branch, start_ms FROM leases WHERE expires_ms > ? ORDER BY taken_ms LIMIT 1000",
      now,
    )
    .toArray()
    .map((row) => ({ ...row, modules: JSON.parse(String(row["modules"])) as unknown }));
}

/** The token state of an agent. `tokens`: the tokens of its profile detail, when the snapshot read them already (#691). */
function tokenStateOf(sql: LogStorage["sql"], agent: string, now: number, tokens?: { state: string }[]): string {
  const live =
    tokens?.map((token) => token.state === "live") ??
    sql
      .exec("SELECT revoked_ms IS NULL AND expires_ms > ? AS live FROM tokens WHERE agent = ?", now, agent)
      .toArray()
      .map((row) => row["live"] === 1);
  return live.includes(true) ? "live" : live.length > 0 ? "ended" : "none";
}

/** The console snapshot. `fullDetails` adds profile fields; a metrics reader leaves them out. */
export function consoleSnapshot(
  desk: ConsoleDesk,
  after: number,
  sockets: WebSocket[],
  now: number,
  fullDetails = true,
  hosts: Map<string, HostView> = desk.hosts.latest(now),
): object {
  const sql = desk.storage.sql;
  const processVersion = desk.process.current().version;
  const profiles = fullDetails ? (desk.profiles ??= new Profiles(desk.storage)) : null;
  desk.log.purge(now);
  // The clean-up does not run at each snapshot (#691), so each part leaves out what is older than this.
  desk.tidy(now);
  const kept = now - RETENTION_MS;
  // Issue #238: every agent list uses one live-state rule; a dead stream does not count.
  const alive = liveStreams(sockets, now),
    clients = liveClients(sockets, now),
    pins = livePins(sockets, now),
    activity = desk.activity.times(now),
    events = desk.activity.byAgent(PROFILE_EVENTS, now),
    statuses = desk.statuses.views(now),
    jobs = desk.jobs.views(now);
  const rows = sql
    .exec(
      "SELECT agent, role, seen FROM console_agents UNION SELECT agent, role, MAX(issued_ms) AS seen FROM tokens WHERE expires_ms > ? AND revoked_ms IS NULL AND role != 'console' AND agent NOT IN (SELECT agent FROM console_agents) GROUP BY agent ORDER BY seen DESC LIMIT 512",
      now,
    )
    .toArray()
    .map((row) => ({ row, agent: String(row["agent"]), receipt: desk.receipt(String(row["agent"])) }));
  const counts = desk.unread.count(
    rows.map(({ agent, receipt: { groups, read } }) => ({
      agent,
      recipients: [agent, "all", ...groups.map((group) => `group:${group}`)],
      read,
    })),
    desk.log.lastSeq(),
    desk.log.purgedThrough(),
  );
  const agents = rows.map(({ row, agent, receipt }) => {
    const unread = counts.get(agent) ?? 0;
    const preflight = desk.preflight.get(agent);
    // Profile groups (#119) are private labels; `groups` holds the inbox groups that delivery uses (#120).
    const { groups: profileGroups, ...profile } = (profiles?.detail(agent, now, events.get(agent) ?? []) ??
      {}) as Record<string, unknown>;
    // Issue #150: "ended" means the agent had tokens and none is live now; no token detail leaves the broker.
    const tokenState = tokenStateOf(sql, agent, now, profile["tokens"] as { state: string }[] | undefined);
    return {
      ...profile,
      ...(profiles ? { profile_groups: profileGroups } : {}),
      agent_id: agent,
      client_version: desk.versions.get(agent),
      // Issue #532: the version pin of the agent (display only), or null.
      pinned_version: pins.get(agent) ?? null,
      ...desk.process.fields(agent, processVersion),
      // Issue #265: the last `coor preflight` result, or null.
      preflight: preflight !== null && Date.parse(preflight.at) >= kept ? preflight : null,
      // Issue #364: the newest host snapshot with its stale mark and flags, or null.
      host: hosts.get(agent) ?? null,
      groups: receipt.groups,
      ...desk.aliases.fields(agent),
      role: row["role"],
      token_state: tokenState,
      last_seen: new Date(Number(row["seen"])).toISOString(),
      live_state: liveState(alive.get(agent) ?? 0, activity.get(agent) ?? null, now),
      // Issue #268: the loop status and the last session result; null for an agent that never set one.
      status: statuses.get(agent) ?? null,
      // Issue #420: the running jobs of the agent, each with its stalled mark.
      jobs: jobs.filter((job) => job.owner === agent),
      streams: alive.get(agent) ?? 0,
      // Issue #463: the client kind of each live stream (display only); empty without one.
      clients: clients.get(agent) ?? [],
      connected: alive.has(agent),
      unread: Math.min(unread, 100),
      unread_more: unread > 100,
      read_through: receipt.read,
      delivered_through: receipt.delivered,
    };
  });
  // NeoTech/agent-swarm#202: a `github:<login>` lease holder works on GitHub only. It has no token and no stream.
  const githubOnly = sql
    .exec(
      "SELECT holder, MIN(taken_ms) AS seen FROM leases WHERE holder LIKE 'github:%' AND expires_ms > ? GROUP BY holder ORDER BY holder LIMIT 256",
      now,
    )
    .toArray()
    .map((row) => ({
      agent_id: String(row["holder"]),
      role: "github-only",
      github_only: true,
      token_state: "none",
      live_state: "gone",
      last_seen: new Date(Number(row["seen"])).toISOString(),
      streams: 0,
      connected: false,
      groups: [],
      unread: 0,
      unread_more: false,
    }));
  const replay = desk.log.replay(after, 100, now);
  return {
    broker_time: now,
    ...replay,
    messages: replay.messages.map((m) => desk.aliases.message(m)),
    aliases: desk.aliases.list(),
    agents: [...agents, ...githubOnly],
    // Issue #517: the process version of the channel; each agent row has its read.
    process: desk.process.current(),
    // Issue #364: the host view: agents by host label, and the short history of each agent with a snapshot.
    hosts: desk.hosts.groups(now, hosts),
    host_history: Object.fromEntries([...hosts.keys()].map((agent) => [agent, desk.hosts.history(agent, now)])),
    activity: desk.activity.newest(100, now),
    leases: snapshotLeases(sql, now),
  };
}
