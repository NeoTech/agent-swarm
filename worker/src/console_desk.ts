// Console snapshots and inbox receipts from Cloudflare Durable Objects SQLite docs; protocol in docs/console.md.
import { Profiles } from "./profiles.js";
import { consoleSnapshot } from "./console_snapshot.js";
import { ClientVersions } from "./client_versions.js";
import { ProcessDesk } from "./process_version.js";
import { PreflightDesk } from "./preflight.js";
import { HostDesk } from "./host_snapshot.js";
import { Aliases } from "./aliases.js";
import { EXACT_RELEASE } from "./lease_release.js";
import { START_TAKE } from "./lease_start_route.js";
import type { LogStorage, MessageLog } from "./log.js";
import type { Metrics } from "./metrics.js";
import type { WorkflowDesk } from "./workflow_desk.js";
import type { Caller, Role } from "./token_rules.js";
import { type Envelope, RETENTION_MS, errorResponse, refusalResponse } from "./protocol.js";
import { record } from "./github_login.js";
import { socketState } from "./commands.js";
import { AgentStatus } from "./agent_status.js";
import { JobTable, type JobView, appendJobNotices, parseJobInput } from "./job_status.js";
import type { ChurnRules } from "./lease_churn.js";
import { churnBox } from "./churn_clear.js";
import { runnerView } from "./runner_service.js";
import { WebSendRate } from "./web_send_rate.js";
const isGroupName = (value: string): boolean => /^[a-z][a-z0-9-]{0,31}$/.test(value);
/** The activity event of a lease route; a heartbeat updates Last seen only (docs/console.md). */
export const leaseEvent = (path: string): string | undefined =>
  path === "/lease/heartbeat"
    ? undefined
    : path === EXACT_RELEASE
      ? "lease/release"
      : path === START_TAKE
        ? "lease/take"
        : path.slice(1);

export class ConsoleDesk {
  readonly versions: ClientVersions;
  /** Issue #517: the process version of the channel and the read of each agent. */
  readonly process: ProcessDesk;
  readonly preflight: PreflightDesk;
  readonly hosts: HostDesk;
  readonly aliases: Aliases;
  profiles?: Profiles;
  readonly statuses: AgentStatus;
  readonly jobs: JobTable;
  /** Issue #525: the message rate of each web console login. */
  readonly webRate: WebSendRate;
  constructor(
    readonly storage: LogStorage,
    readonly log: MessageLog,
  ) {
    this.aliases = new Aliases(storage);
    this.versions = new ClientVersions(storage);
    this.process = new ProcessDesk(storage);
    this.statuses = new AgentStatus(storage);
    this.jobs = new JobTable(storage);
    this.preflight = new PreflightDesk(storage);
    this.hosts = new HostDesk(storage);
    this.webRate = new WebSendRate(storage);
    storage.sql.exec("CREATE INDEX IF NOT EXISTS messages_recipient ON messages (recipient, seq)");
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS console_broadcast_rate (id INTEGER PRIMARY KEY, minute INTEGER NOT NULL, count INTEGER NOT NULL)",
    );
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS console_agents (agent TEXT PRIMARY KEY, role TEXT NOT NULL, seen INTEGER NOT NULL)",
    );
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS inbox_receipts (agent TEXT PRIMARY KEY, delivered INTEGER NOT NULL DEFAULT 0, read_seq INTEGER NOT NULL DEFAULT 0, groups_json TEXT NOT NULL DEFAULT '[]')",
    );
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS console_activity (seq INTEGER PRIMARY KEY, agent TEXT NOT NULL, event TEXT NOT NULL, ts INTEGER NOT NULL)",
    );
  }

  purge(now: number): void {
    this.statuses.purge(now);
    this.jobs.purge(now);
    this.storage.sql.exec("DELETE FROM console_agents WHERE seen < ?", now - RETENTION_MS);
    this.storage.sql.exec("DELETE FROM console_activity WHERE ts < ?", now - RETENTION_MS);
    this.preflight.purge(now);
    this.hosts.purge(now);
    this.process.purge(now);
    this.storage.sql.exec(
      "DELETE FROM client_versions WHERE agent NOT IN (SELECT agent FROM console_agents) AND agent NOT IN (SELECT agent FROM tokens WHERE expires_ms > ? AND revoked_ms IS NULL)",
      now,
    );
    this.storage.sql.exec(
      "DELETE FROM inbox_receipts WHERE agent NOT IN (SELECT agent FROM console_agents) AND agent NOT IN (SELECT agent FROM tokens WHERE expires_ms > ? AND revoked_ms IS NULL)",
      now,
    );
  }

  nextExpiry(): number | null {
    const row = this.storage.sql
      .exec(
        "SELECT MIN(t) AS oldest FROM (SELECT MIN(seen) AS t FROM console_agents UNION ALL SELECT MIN(ts) AS t FROM console_activity)",
      )
      .toArray()[0];
    return typeof row?.["oldest"] === "number" ? row["oldest"] + RETENTION_MS + 1 : null;
  }

  broadcastWait(now: number): number {
    const row = this.storage.sql.exec("SELECT minute, count FROM console_broadcast_rate WHERE id = 1").toArray()[0];
    return row?.["minute"] === Math.floor(now / 60_000) && Number(row["count"]) >= 6
      ? 60 - Math.floor((now % 60_000) / 1000)
      : 0;
  }

  countBroadcast(now: number): void {
    const minute = Math.floor(now / 60_000);
    this.storage.sql.exec(
      "INSERT INTO console_broadcast_rate VALUES (1, ?, 1) ON CONFLICT(id) DO UPDATE SET count = CASE WHEN minute = excluded.minute THEN count + 1 ELSE 1 END, minute = excluded.minute",
      minute,
    );
  }

  /** The admission hook of the gate: a new client version of an agent updates Last seen. */
  admitted(caller: Caller, version: string | null, now: number): void {
    if (caller.role !== "console" && this.versions.seen(caller.agent, version))
      this.seen(caller.agent, caller.role, now);
  }

  seen(agent: string, role: Role, now: number, event?: string): void {
    if (!agent || role === "console") return;
    this.storage.transactionSync(() => {
      this.storage.sql.exec(
        "INSERT INTO console_agents VALUES (?, ?, ?) ON CONFLICT(agent) DO UPDATE SET role=excluded.role, seen=excluded.seen",
        agent,
        role,
        now,
      );
      if (event !== undefined) {
        this.storage.sql.exec("INSERT INTO console_activity (agent, event, ts) VALUES (?, ?, ?)", agent, event, now);
        this.storage.sql.exec(
          "DELETE FROM console_activity WHERE seq <= (SELECT MAX(seq) FROM console_activity) - 1000",
        );
      }
    });
  }

  /** The status route (#268): the caller changes its own status. It updates Last seen and adds no activity event. */
  status(caller: Caller, value: unknown, now: number): Response {
    this.seen(caller.agent, caller.role, now);
    // Issue #420: a job change (job_start, job_progress, job_end) goes to the job table of the caller.
    const job = parseJobInput(value);
    if (job !== null) return job.ok ? this.jobs.serve(caller.agent, job.value, now) : refusalResponse(job.refusal);
    return this.statuses.serve(caller.agent, value, now);
  }

  /** The running jobs (#420), for the presence route. */
  jobViews(now: number): JobView[] {
    return this.jobs.views(now);
  }

  /** The time of the next job trigger that has no notice yet (#420), for the alarm. */
  nextJobDeadline(): number | null {
    return this.jobs.nextDeadline();
  }

  /** One notice to the owner of each job that became stalled (#420), one transaction; see appendJobNotices. */
  jobNotices(now: number): Envelope[] {
    return appendJobNotices(this.storage, this.log, this.jobs, now);
  }

  /** The agents with a stalled session (#387). */
  stalledAgents(now: number): Set<string> {
    return this.statuses.stalled(now);
  }

  /** The newest activity event of each agent (#238); a disconnect is not activity. */
  activityTimes(): Map<string, number> {
    const rows = this.storage.sql
      .exec("SELECT agent, MAX(ts) AS ts FROM console_activity WHERE event != 'disconnect' GROUP BY agent")
      .toArray();
    return new Map(rows.map((row) => [String(row["agent"]), Number(row["ts"])]));
  }

  operator(caller: Caller): { github_id: number; login: string } | undefined {
    if (caller.role !== "console" || caller.token === null) return undefined;
    const row = this.storage.sql
      .exec("SELECT account, login FROM console_sessions WHERE token_id = ?", caller.token)
      .toArray()[0];
    if (typeof row?.["account"] !== "number" || typeof row["login"] !== "string")
      throw new Error("console session missing");
    return { github_id: row["account"], login: row["login"] };
  }

  receipt(agent: string): { delivered: number; read: number; groups: string[] } {
    const row = this.storage.sql.exec("SELECT * FROM inbox_receipts WHERE agent = ?", agent).toArray()[0];
    return {
      delivered: Number(row?.["delivered"] ?? 0),
      read: Number(row?.["read_seq"] ?? 0),
      groups: JSON.parse(typeof row?.["groups_json"] === "string" ? row["groups_json"] : "[]") as string[],
    };
  }

  /** A direct message stays pending even if a new monitor starts at the head. */
  pendingAfter(agent: string, now: number): number | undefined {
    this.log.purge(now);
    const row = this.storage.sql
      .exec(
        "SELECT MIN(seq) AS first FROM messages WHERE recipient = ? AND kind IN ('msg', 'command') AND seq > ?",
        agent,
        this.receipt(agent).read,
      )
      .toArray()[0];
    return typeof row?.["first"] === "number" ? row["first"] - 1 : undefined;
  }

  inbox(caller: Caller, query: URLSearchParams, value: unknown, now: number): Response {
    const groups = query.getAll("group");
    if ([...query.keys()].some((key) => key !== "group") || groups.length > 32 || !groups.every(isGroupName))
      return errorResponse(400, "bad_request", "inbox accepts at most 32 group names");
    return this.storage.transactionSync(() => {
      const receipt = this.receipt(caller.agent);
      if (value !== null) {
        const { through } = record(value);
        if (
          Object.keys(record(value)).length !== 1 ||
          typeof through !== "number" ||
          !Number.isSafeInteger(through) ||
          through < 0 ||
          through > receipt.delivered
        )
          return errorResponse(400, "bad_request", "acknowledge only a delivered sequence");
        this.storage.sql.exec(
          "UPDATE inbox_receipts SET read_seq = MAX(read_seq, ?) WHERE agent = ?",
          through,
          caller.agent,
        );
        return Response.json({ read_through: Math.max(receipt.read, through) });
      }
      const head = this.log.replay(receipt.read, 1, now);
      const recipients = [caller.agent, "all", ...groups.map((group) => `group:${group}`)];
      const rows = this.storage.sql
        .exec(
          `SELECT seq FROM messages WHERE seq > ? AND kind IN ('msg', 'command') AND sender != ? AND recipient IN (${recipients.map(() => "?").join(",")}) ORDER BY seq LIMIT 100`,
          receipt.read,
          caller.agent,
          ...recipients,
        )
        .toArray();
      const messages = rows.flatMap((row) => this.log.replay(Number(row["seq"]) - 1, 1, now).messages);
      const through = rows.length === 100 ? Number(rows.at(-1)?.["seq"]) : head.last_seq;
      const delivered = Math.max(receipt.delivered, through);
      this.storage.sql.exec(
        "INSERT INTO inbox_receipts VALUES (?, ?, ?, ?) ON CONFLICT(agent) DO UPDATE SET delivered = excluded.delivered, groups_json = excluded.groups_json",
        caller.agent,
        delivered,
        receipt.read,
        JSON.stringify(groups),
      );
      return Response.json(
        {
          messages: messages.map((m) => this.aliases.message(m)),
          through,
          read_through: receipt.read,
          delivered_through: delivered,
          ...(head.gap === undefined ? {} : { gap: head.gap }),
        },
        { headers: { "Cache-Control": "no-store" } },
      );
    });
  }

  response(
    after: number,
    sockets: WebSocket[],
    now: number,
    metrics: Metrics,
    workflow: WorkflowDesk,
    fullDetails = true,
  ): Response {
    const streams = sockets.flatMap((ws) => {
      const s = socketState(ws);
      return ws.readyState === WebSocket.OPEN && s !== null && (s.expires === null || s.expires > now)
        ? [{ agent_id: s.agent }]
        : [];
    });
    const snapshot = this.snapshot(after, sockets, now, fullDetails) as {
      leases: { key: unknown; taken_ms: unknown }[];
    };
    const queue = workflow.snapshot() as { rules?: Partial<ChurnRules> };
    return Response.json(
      {
        ...snapshot,
        queue,
        // Issue #264: the lease keys that agents take and release again and again; issue #332: less the cleared items.
        churn: churnBox(this.storage, snapshot.leases, queue.rules, now),
        // Issue #304: the runner hosts and runners of the channel. No field has a secret.
        runners: runnerView(this.storage.sql, now),
        metrics: {
          ...metrics.snapshot(now),
          gauges: { ...(metrics.gauges(streams, now, workflow) as object), hosts: this.hosts.gauges(now) },
        },
      },
      { headers: { "Cache-Control": "no-store" } },
    );
  }

  snapshot(after: number, sockets: WebSocket[], now: number, fullDetails = true): object {
    return consoleSnapshot(this, after, sockets, now, fullDetails);
  }
}
