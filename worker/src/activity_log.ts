// The activity events of a channel (docs/console.md) with a copy in memory, so that a snapshot does not read the table for each agent (NeoTech/agent-swarm#691); Cloudflare Durable Objects docs (one object is the only writer of its SQLite storage).
import type { LogStorage } from "./log.js";
import { RETENTION_MS } from "./protocol.js";

/** The most events that the channel keeps. The oldest goes first. */
const MAX_EVENTS = 1000;

export interface ActivityEvent {
  seq: number;
  agent: string;
  event: string;
  ts: number;
}

/**
 * The table `console_activity`. The first read loads it (at most about
 * MAX_EVENTS rows); each later write changes the table and the copy. Only this
 * class writes the table.
 */
export class ActivityLog {
  /** The kept events, oldest first, or null when no read loaded them. */
  private events: ActivityEvent[] | null = null;

  constructor(private readonly storage: LogStorage) {
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS console_activity (seq INTEGER PRIMARY KEY, agent TEXT NOT NULL, event TEXT NOT NULL, ts INTEGER NOT NULL)",
    );
  }

  /** Store one event. The caller runs this in its transaction and calls `stored` after the commit. */
  insert(agent: string, event: string, ts: number): ActivityEvent {
    const row = this.storage.sql
      .exec("INSERT INTO console_activity (agent, event, ts) VALUES (?, ?, ?) RETURNING seq", agent, event, ts)
      .toArray()[0];
    this.storage.sql.exec(
      `DELETE FROM console_activity WHERE seq <= (SELECT MAX(seq) FROM console_activity) - ${MAX_EVENTS}`,
    );
    return { seq: Number(row?.["seq"]), agent, event, ts };
  }

  /** Add a committed event to the copy. */
  stored(event: ActivityEvent): void {
    if (this.events === null) return;
    this.events.push(event);
    if ((this.events[0]?.seq ?? Infinity) <= event.seq - MAX_EVENTS)
      this.events = this.events.filter((old) => old.seq > event.seq - MAX_EVENTS);
  }

  /** Delete the events that are older than the retention time. Without one, this changes nothing. */
  purge(now: number): void {
    if (this.kept(now).length === this.events?.length) return;
    this.storage.sql.exec("DELETE FROM console_activity WHERE ts < ?", now - RETENTION_MS);
    this.events = null;
  }

  /** The time of the oldest event, or null without one. It reads the table only when no read loaded it. */
  oldest(): number | null {
    if (this.events !== null)
      return this.events.reduce<number | null>((min, { ts }) => (min === null || ts < min ? ts : min), null);
    const row = this.storage.sql.exec("SELECT MIN(ts) AS oldest FROM console_activity").toArray()[0];
    return typeof row?.["oldest"] === "number" ? row["oldest"] : null;
  }

  /** The events of the retention time, oldest first. */
  private kept(now: number): ActivityEvent[] {
    this.events ??= this.storage.sql
      .exec("SELECT seq, agent, event, ts FROM console_activity ORDER BY seq")
      .toArray()
      .map((row) => ({
        seq: Number(row["seq"]),
        agent: String(row["agent"]),
        event: String(row["event"]),
        ts: Number(row["ts"]),
      }));
    return this.events.filter((event) => event.ts >= now - RETENTION_MS);
  }

  /** The newest events of the channel, newest first. */
  newest(limit: number, now: number): ActivityEvent[] {
    return this.kept(now)
      .slice(-limit)
      .reverse()
      .map((event) => ({ ...event }));
  }

  /** The newest events of each agent, newest first, at most `limit` for one agent. */
  byAgent(limit: number, now: number): Map<string, { event: string; ts: number }[]> {
    const lists = new Map<string, { event: string; ts: number }[]>();
    for (const { agent, event, ts } of this.kept(now).reverse()) {
      const list = lists.get(agent);
      if (list === undefined) lists.set(agent, [{ event, ts }]);
      else if (list.length < limit) list.push({ event, ts });
    }
    return lists;
  }

  /** The time of the newest event of each agent (#238); a disconnect is not activity. */
  times(now: number): Map<string, number> {
    const times = new Map<string, number>();
    for (const { agent, event, ts } of this.kept(now))
      if (event !== "disconnect") times.set(agent, Math.max(ts, times.get(agent) ?? ts));
    return times;
  }
}
