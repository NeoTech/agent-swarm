// The console snapshot (docs/console.md): agents, leases, messages, the process version and the host history. Moved out of console_desk.ts for the 400-line limit (NeoTech/agent-swarm#517).

import type { ConsoleDesk } from "./console_desk.js";
import { liveClients, livePins, liveState, liveStreams } from "./live_state.js";
import type { LogStorage } from "./log.js";
import { Profiles } from "./profiles.js";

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

/** The console snapshot. `fullDetails` adds profile fields; a metrics reader leaves them out. */
export function consoleSnapshot(
  desk: ConsoleDesk,
  after: number,
  sockets: WebSocket[],
  now: number,
  fullDetails = true,
): object {
  const sql = desk.storage.sql;
  const processVersion = desk.process.current().version;
  const profiles = fullDetails ? (desk.profiles ??= new Profiles(desk.storage)) : null;
  desk.log.purge(now);
  desk.purge(now);
  // Issue #238: every agent list uses one live-state rule; a dead stream does not count.
  const alive = liveStreams(sockets, now),
    clients = liveClients(sockets, now),
    pins = livePins(sockets, now),
    activity = desk.activityTimes(),
    statuses = desk.statuses.views(now),
    jobs = desk.jobs.views(now),
    hosts = desk.hosts.latest(now);
  const agents = sql
    .exec(
      "SELECT agent, role, seen FROM console_agents UNION SELECT agent, role, MAX(issued_ms) AS seen FROM tokens WHERE expires_ms > ? AND revoked_ms IS NULL AND role != 'console' AND agent NOT IN (SELECT agent FROM console_agents) GROUP BY agent ORDER BY seen DESC LIMIT 512",
      now,
    )
    .toArray()
    .map((row) => {
      const agent = String(row["agent"]),
        receipt = desk.receipt(agent);
      const recipients = [agent, "all", ...receipt.groups.map((group) => `group:${group}`)];
      let unread = 0;
      for (const recipient of recipients) {
        unread += Number(
          sql
            .exec(
              "SELECT COUNT(*) AS n FROM (SELECT seq FROM messages WHERE recipient = ? AND seq > ? AND kind IN ('msg', 'command') AND sender != ? LIMIT ?)",
              recipient,
              receipt.read,
              agent,
              101 - unread,
            )
            .toArray()[0]?.["n"] ?? 0,
        );
        if (unread > 100) break;
      }
      // Issue #150: "ended" means the agent had tokens and none is live now; no token detail leaves the broker.
      const tokens = sql
        .exec(
          "SELECT COUNT(*) AS n, SUM(CASE WHEN revoked_ms IS NULL AND expires_ms > ? THEN 1 ELSE 0 END) AS live FROM tokens WHERE agent = ?",
          now,
          agent,
        )
        .toArray()[0];
      const tokenState = Number(tokens?.["live"] ?? 0) > 0 ? "live" : Number(tokens?.["n"] ?? 0) > 0 ? "ended" : "none";
      // Profile groups (#119) are private labels; `groups` holds the inbox groups that delivery uses (#120).
      const { groups: profileGroups, ...profile } = (profiles?.detail(agent, now) ?? {}) as Record<string, unknown>;
      return {
        ...profile,
        ...(profiles ? { profile_groups: profileGroups } : {}),
        agent_id: agent,
        client_version: desk.versions.get(agent),
        // Issue #532: the version pin of the agent (display only), or null.
        pinned_version: pins.get(agent) ?? null,
        ...desk.process.fields(agent, processVersion),
        // Issue #265: the last `coor preflight` result, or null.
        preflight: desk.preflight.get(agent),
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
    hosts: desk.hosts.groups(now),
    host_history: Object.fromEntries([...hosts.keys()].map((agent) => [agent, desk.hosts.history(agent)])),
    activity: sql.exec("SELECT * FROM console_activity ORDER BY seq DESC LIMIT 100").toArray(),
    leases: snapshotLeases(sql, now),
  };
}
