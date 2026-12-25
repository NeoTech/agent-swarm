// The limits of the sequence and of the times of a channel, and the repair of a log that is past them (docs/protocol.md, sections 5 and 20; NeoTech/agent-swarm#642); ECMAScript Number.MAX_SAFE_INTEGER, Cloudflare Durable Objects SQLite storage API docs.

import type { LogStorage } from "./log.js";

/** The most that the clocks of two brokers can differ in a backup and its restore. */
export const CLOCK_SKEW_MS = 5 * 60_000;
/**
 * The largest counter (sequence, queue serial, train serial) of a restored
 * channel. A counter only goes up, by 1 for each message or entry, and it must
 * stay an exact integer: 10^12 steps are left above this limit.
 */
export const MAX_COUNTER = Number.MAX_SAFE_INTEGER - 1e12;
/** A repaired log starts after this number: above each real cursor of a reader, and far below the limit. */
export const SEQ_RESTART = 1e12;

type Sql = LogStorage["sql"];

const meta = (sql: Sql, key: string): number =>
  Number(sql.exec("SELECT num FROM meta WHERE key = ?", key).toArray()[0]?.["num"] ?? 0);

/**
 * Give the kept messages new numbers when the sequence is past MAX_COUNTER (a
 * snapshot that an older broker restored). The order, the texts and the retry
 * keys stay. `reply_to` and the read positions of the inbox move with the
 * messages. A reader with a cursor below SEQ_RESTART gets each kept message
 * after a gap; a reader with a cursor above the new end gets a clear refusal.
 */
export function repairSequence(storage: LogStorage): void {
  const sql = storage.sql;
  if (meta(sql, "last_seq") <= MAX_COUNTER) return;
  try {
    storage.transactionSync(() => renumber(sql));
    console.warn("coor: the message sequence was past its limit: the kept messages have new numbers");
  } catch (error) {
    // The kept messages stay readable. The next start tries again.
    console.error("coor: the repair of the sequence failed:", error instanceof Error ? error.message : "unknown error");
  }
}

function renumber(sql: Sql): void {
  // The kept messages are purged_through + 1 to last_seq with no hole, so one shift moves all of them.
  const shift = meta(sql, "purged_through") - SEQ_RESTART;
  const replies = sql
    .exec(
      `SELECT seq, extra FROM messages WHERE kind IN ('msg', 'command', 'ack') AND extra LIKE '%"reply_to"%' ORDER BY seq`,
    )
    .toArray();
  for (const row of replies) {
    const extra = JSON.parse(String(row["extra"])) as Record<string, unknown>;
    const target = extra["reply_to"];
    if (typeof target !== "number" || target <= shift) continue;
    sql.exec(
      "UPDATE messages SET extra = ? WHERE seq = ?",
      JSON.stringify({ ...extra, reply_to: target - shift }),
      Number(row["seq"]),
    );
  }
  sql.exec("UPDATE messages SET seq = seq - ?", shift);
  sql.exec("UPDATE meta SET num = num - ? WHERE key IN ('last_seq', 'purged_through')", shift);
  const inbox = sql.exec("SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'inbox_receipts'").toArray();
  if (inbox.length > 0)
    for (const column of ["delivered", "read_seq"])
      sql.exec(`UPDATE inbox_receipts SET ${column} = ${column} - ? WHERE ${column} > ?`, shift, shift);
}

/**
 * Bring the message times back to the broker clock when the newest one is
 * further ahead than a clock difference can be. Without this, each later
 * message gets that time and the retention deletes nothing.
 */
export function repairTimes(storage: LogStorage, now: number): void {
  const sql = storage.sql;
  // A restore permits one difference to the export time, and one from the export time to its own clock.
  if (meta(sql, "last_ts") <= now + 2 * CLOCK_SKEW_MS) return;
  storage.transactionSync(() => {
    sql.exec("UPDATE messages SET ts_ms = ? WHERE ts_ms > ?", now, now);
    sql.exec("UPDATE meta SET num = ? WHERE key = 'last_ts'", now);
  });
  console.warn("coor: the message times were ahead of the broker clock: they have the time of now");
}
