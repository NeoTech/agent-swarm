// Message rate of a web console login (HTTP Basic), which has no token and thus no token limit: a fixed window on SQLite per Cloudflare Durable Objects storage docs; docs/protocol.md, section 13, NeoTech/agent-swarm#525.
import type { LogStorage } from "./log.js";
import { RATE_WINDOW_MS } from "./token_table.js";
import { type Caller, defaultLimits } from "./token_rules.js";

/** The stored messages that one web console user can send to one channel in one minute: the default of a console token. */
export const WEB_MESSAGES_PER_MINUTE = defaultLimits("console").messages_per_minute;

export class WebSendRate {
  constructor(private readonly storage: LogStorage) {
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS web_send_rate (user TEXT PRIMARY KEY, win_start INTEGER NOT NULL, win_count INTEGER NOT NULL)",
    );
  }

  /** The seconds until the web login can send again, or 0. Only a web login has a legacy sender; each other caller gets 0. */
  wait(caller: Caller, now: number): number {
    if (caller.legacySender === undefined) return 0;
    const row = this.storage.sql
      .exec("SELECT win_start, win_count FROM web_send_rate WHERE user = ?", caller.legacySender)
      .toArray()[0];
    if (row === undefined) return 0;
    const start = Number(row["win_start"]);
    // A broker clock that went back starts a new window, as for a token.
    if (now < start || now - start >= RATE_WINDOW_MS) return 0;
    if (Number(row["win_count"]) < WEB_MESSAGES_PER_MINUTE) return 0;
    return Math.max(1, Math.ceil((start + RATE_WINDOW_MS - now) / 1000));
  }

  /** Count one stored message of a web login. */
  count(caller: Caller, now: number): void {
    if (caller.legacySender === undefined) return;
    const sql = this.storage.sql;
    // A row of an ended window has no effect, so the table stays as small as the users of this minute.
    sql.exec("DELETE FROM web_send_rate WHERE win_start > ? OR win_start <= ?", now, now - RATE_WINDOW_MS);
    sql.exec(
      "INSERT INTO web_send_rate VALUES (?, ?, 1) ON CONFLICT(user) DO UPDATE SET win_count = win_count + 1",
      caller.legacySender,
      now,
    );
  }
}
