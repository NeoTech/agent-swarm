// The waiting line for build slots (NeoTech/agent-swarm#389): a first-come list in the channel's SQLite storage; an entry lives while the agent asks again. The rule is the proposal of that issue, no outside source.

import type { LogStorage } from "./log.js";

/** An entry is dropped when its agent has not asked for this long. The CLI asks every few seconds. */
export const QUEUE_TTL_MS = 120_000;

/** One agent that waits for a slot. `host` null means any host. */
export interface Waiting {
  agent: string;
  host: string | null;
  seq: number;
}

/** The waiting line. The class holds no state: the table does. */
export class BuildQueue {
  constructor(private readonly storage: LogStorage) {
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS build_queue (seq INTEGER PRIMARY KEY AUTOINCREMENT, agent TEXT NOT NULL UNIQUE, host TEXT, asked_ms INTEGER NOT NULL)",
    );
  }

  /** The live entries, first come first. Entries that were not renewed within the time to live are deleted first. */
  waiting(now: number): Waiting[] {
    return this.storage.transactionSync(() => {
      this.storage.sql.exec("DELETE FROM build_queue WHERE asked_ms < ?", now - QUEUE_TTL_MS);
      return this.storage.sql
        .exec("SELECT seq, agent, host FROM build_queue ORDER BY seq")
        .toArray()
        .map((row) => ({
          agent: String(row["agent"]),
          host: typeof row["host"] === "string" ? row["host"] : null,
          seq: Number(row["seq"]),
        }));
    });
  }

  /** Join the line, or renew the entry (it keeps its place). A new wish for a host replaces the old one. */
  join(agent: string, host: string | null, now: number): void {
    this.storage.sql.exec(
      "INSERT INTO build_queue (agent, host, asked_ms) VALUES (?, ?, ?) ON CONFLICT(agent) DO UPDATE SET host = excluded.host, asked_ms = excluded.asked_ms",
      agent,
      host,
      now,
    );
  }

  /** Leave the line. True when the agent was in it. */
  leave(agent: string): boolean {
    return this.storage.transactionSync(() => {
      const was = this.storage.sql.exec("SELECT 1 AS one FROM build_queue WHERE agent = ?", agent).toArray().length > 0;
      this.storage.sql.exec("DELETE FROM build_queue WHERE agent = ?", agent);
      return was;
    });
  }
}
