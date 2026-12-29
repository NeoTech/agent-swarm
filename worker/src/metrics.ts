// Durable counters and histograms for docs/protocol.md; Cloudflare Durable Objects SQLite storage API.
import type { WorkflowDesk } from "./workflow_desk.js";
import type { LogStorage } from "./log.js";
import { LEASE_KINDS } from "./protocol.js";

const HOUR = 3_600_000;
export const HOLD_BUCKETS = [1000, 60_000, 300_000, 900_000, 3_600_000, 5_400_000];
const COUNTERS = ["lease.take", "lease.renew", "lease.release", "lease.refused", "lease.expired", "messages.accepted"];

export class Metrics {
  /** The hour of the last clean-up: one for each hour, not one for each count (#691). */
  private cleaned = -1;
  constructor(private readonly storage: LogStorage) {
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS metric_counts (name TEXT NOT NULL, hour INTEGER NOT NULL, value INTEGER NOT NULL, PRIMARY KEY(name, hour))",
    );
    storage.sql.exec("CREATE TABLE IF NOT EXISTS metric_start (time INTEGER NOT NULL)");
    storage.sql.exec("INSERT INTO metric_start SELECT ? WHERE NOT EXISTS (SELECT 1 FROM metric_start)", Date.now());
  }

  count(name: string, now: number, amount = 1): void {
    const hour = Math.floor(now / HOUR);
    for (const slot of [-1, hour])
      this.storage.sql.exec(
        "INSERT INTO metric_counts VALUES (?, ?, ?) ON CONFLICT(name, hour) DO UPDATE SET value = value + excluded.value",
        name,
        slot,
        amount,
      );
    // Only the current UTC hour is needed. Lifetime totals stay in slot -1. No read shows an older hour.
    if (this.cleaned === hour) return;
    this.storage.sql.exec("DELETE FROM metric_counts WHERE hour >= 0 AND hour < ?", hour);
    this.cleaned = hour;
  }

  /** Count `amount` HTTP answers of one kind. */
  http(route: string, status: number, send: boolean, now: number, amount = 1): void {
    this.storage.transactionSync(() => {
      this.count(`http.${route}.${Math.floor(status / 100)}xx`, now, amount);
      if (status === 429) this.count(`http.${route}.429`, now, amount);
      if (send && status >= 400) {
        const reason = status === 401 || status === 403 ? "auth" : String(status);
        this.count(`messages.refused.${reason}`, now, amount);
      }
    });
  }

  hold(kind: string, duration: number, now: number): void {
    duration = Math.max(0, duration);
    const name = `lease.hold_ms.${kind}`;
    this.count(`${name}.count`, now);
    this.count(`${name}.sum`, now, duration);
    for (const bound of HOLD_BUCKETS) if (duration <= bound) this.count(`${name}.le.${bound}`, now);
  }

  snapshot(now: number): {
    since: number;
    hour_start: string;
    counters: Record<string, { total: number; hour: number }>;
    histograms: Record<string, { count: number; sum: number; buckets: Record<string, number> }>;
  } {
    const hour = Math.floor(now / HOUR);
    const counters: Record<string, { total: number; hour: number }> = {};
    for (const name of COUNTERS) counters[name] = { total: 0, hour: 0 };
    for (const row of this.storage.sql
      .exec("SELECT * FROM metric_counts WHERE hour = -1 OR hour = ?", hour)
      .toArray()) {
      const name = String(row["name"]);
      const entry = counters[name] ?? { total: 0, hour: 0 };
      if (row["hour"] === -1) entry.total = Number(row["value"]);
      else entry.hour = Number(row["value"]);
      counters[name] = entry;
    }
    const histograms: Record<string, { count: number; sum: number; buckets: Record<string, number> }> = {};
    for (const kind of [...LEASE_KINDS, "review_issue"]) {
      const name = `lease.hold_ms.${kind}`;
      const count = counters[`${name}.count`]?.total ?? 0;
      const buckets: Record<string, number> = {};
      for (const bound of HOLD_BUCKETS) buckets[String(bound)] = counters[`${name}.le.${bound}`]?.total ?? 0;
      buckets["+Inf"] = count;
      histograms[name] = { count, sum: counters[`${name}.sum`]?.total ?? 0, buckets };
    }
    for (const name of Object.keys(counters)) if (name.startsWith("lease.hold_ms.")) delete counters[name];
    const since = Number(this.storage.sql.exec("SELECT time FROM metric_start").toArray()[0]?.["time"]);
    return { since, hour_start: new Date(hour * HOUR).toISOString(), counters, histograms };
  }

  gauges(sockets: { agent_id: string }[], now: number, workflow: WorkflowDesk): unknown {
    const live: Record<string, number> = Object.fromEntries(LEASE_KINDS.map((kind) => [kind, 0]));
    for (const row of this.storage.sql
      .exec("SELECT kind, COUNT(*) AS n FROM leases WHERE expires_ms > ? GROUP BY kind", now)
      .toArray())
      live[String(row["kind"])] = Number(row["n"]);
    return {
      live_leases: live,
      ...workflow.gauges(now),
      connected_agents: new Set(sockets.map((socket) => socket.agent_id)).size,
      open_streams: sockets.length,
    };
  }
}
