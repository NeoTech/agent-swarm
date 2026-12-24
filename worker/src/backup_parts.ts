// A channel snapshot in parts, for a log over the size limit of one snapshot (issue #630): the message runs of an export, and the staging tables of a restore; Cloudflare Durable Objects SQLite transaction API.

import {
  BackupRefused,
  MESSAGE,
  MESSAGE_OPTIONAL,
  type Row,
  type Run,
  bad,
  checkMessages,
  exact,
  insertRows,
  object,
  sameChannel,
  stored,
  whole,
} from "./backup_rows.js";
import type { LogStorage } from "./log.js";

/** The most message bytes of one part. The first part has fewer when its leases and queue state need the space. */
export const PART_BYTES = 4 * 1024 * 1024;
/** Format 3 is a snapshot in parts. The first part has all of format 2, but only the first messages. */
export const PARTS_FORMAT = 3;
/** The rows of one read, so that the broker holds only a little more than one part. */
const PAGE_ROWS = 200;
/** Fewer bytes than the field names, quotes and numbers of one message row in JSON. */
const ROW_BYTES = 90;

const COLUMNS = [...MESSAGE, ...MESSAGE_OPTIONAL].join(",");

/** A later part: only the messages after `after`. The other fields name the first part that it belongs to. */
export interface Tail {
  format: typeof PARTS_FORMAT;
  channel: string;
  exported_ms: number;
  last_seq: number;
  after: number;
  messages: Row[];
}

/** The fields of the first part that a later part or the commit needs. */
export interface Head {
  channel: string;
  exported_ms: number;
  last_seq: number;
  last_ts: number;
  messages: Row[];
  leases: Row[];
}

export function jsonBytes(value: unknown): number {
  return new TextEncoder().encode(JSON.stringify(value)).length;
}

/** A lower bound of the JSON bytes of the log. It loads no message, so a large log does not fill the memory. */
export function logBytes(storage: LogStorage): number {
  const size = (column: string): string => `COALESCE(LENGTH(CAST(${column} AS BLOB)), 0)`;
  const sum = ["sender", "recipient", "body", "nonce", "kind", "extra"].map(size).join(" + ");
  const row = storage.sql.exec(`SELECT COALESCE(SUM(${ROW_BYTES} + ${sum}), 0) AS n FROM messages`).toArray()[0];
  return Number(row?.["n"] ?? 0);
}

/**
 * The messages after `after`, up to `last`, until they fill `budget` bytes. It gives at least `least` messages, if
 * there are so many: a later part must have one, so that the export advances.
 */
export function messageRun(storage: LogStorage, after: number, last: number, budget: number, least = 1): Row[] {
  const run: Row[] = [];
  let bytes = 0;
  let next = after;
  while (next < last) {
    const page = storage.sql
      .exec(`SELECT ${COLUMNS} FROM messages WHERE seq > ? AND seq <= ? ORDER BY seq LIMIT ?`, next, last, PAGE_ROWS)
      .toArray() as Row[];
    if (page.length === 0) break;
    for (const item of page) {
      const row = stored(item, MESSAGE_OPTIONAL);
      bytes += jsonBytes(row) + 1;
      if (run.length >= least && bytes > budget) return run;
      run.push(row);
      next = whole(row["seq"]);
    }
  }
  return run;
}

/**
 * A part after the first one. A stored message never changes, and the caller names the last seq of the first part,
 * so all parts together are the log at the time of the first part.
 */
export function exportTail(storage: LogStorage, channel: string, input: Record<string, unknown>, newest: number): Tail {
  exact(input, ["after", "last_seq", "exported_ms"]);
  const after = whole(input["after"]);
  const last = whole(input["last_seq"]);
  const exported = whole(input["exported_ms"]);
  if (after >= last || last > newest) throw new BackupRefused("the request for a backup part does not match the log");
  const messages = messageRun(storage, after, last, PART_BYTES);
  if (messages[0]?.["seq"] !== after + 1)
    throw new BackupRefused("the log no longer has the messages of this backup part; start the export again");
  return { format: PARTS_FORMAT, channel, exported_ms: exported, last_seq: last, after, messages };
}

/**
 * The parts of a restore that is not complete. They stay in tables of their own: the channel stays empty until the
 * last part is here, and then one transaction writes all of it. A new first part starts again.
 */
export class RestoreStaging<H extends Head> {
  constructor(private readonly storage: LogStorage) {
    // A new channel object: the restore that was in progress does not continue. Do not keep its messages.
    this.clear();
  }

  clear(): void {
    this.storage.sql.exec("DROP TABLE IF EXISTS restore_messages");
    this.storage.sql.exec("DROP TABLE IF EXISTS restore_leases");
    this.storage.sql.exec("DROP TABLE IF EXISTS restore_head");
  }

  /** Keep a checked first part. */
  begin(head: H, run: Run): void {
    this.clear();
    const sql = this.storage.sql;
    sql.exec(
      "CREATE TABLE restore_messages (seq INTEGER PRIMARY KEY, ts_ms INTEGER NOT NULL, sender TEXT NOT NULL, recipient TEXT NOT NULL, body TEXT NOT NULL, nonce TEXT, kind TEXT NOT NULL, extra TEXT, kind_v INTEGER)",
    );
    sql.exec(
      "CREATE TABLE restore_head (id INTEGER PRIMARY KEY, body TEXT NOT NULL, seq INTEGER NOT NULL, ts_ms INTEGER NOT NULL)",
    );
    // One row for each lease: a row of a Durable Object has at most 2 MB, and all leases together can have more.
    sql.exec("CREATE TABLE restore_leases (id INTEGER PRIMARY KEY, body TEXT NOT NULL)");
    for (const lease of head.leases) sql.exec("INSERT INTO restore_leases (body) VALUES (?)", JSON.stringify(lease));
    sql.exec(
      "INSERT INTO restore_head VALUES (1, ?, ?, ?)",
      JSON.stringify({ ...head, messages: [], leases: [] }),
      run.seq,
      run.time,
    );
    insertRows(this.storage, "restore_messages", [...MESSAGE, ...MESSAGE_OPTIONAL], run.messages);
  }

  /** Check a later part against the first part, and keep it. It answers with the first part and the last seq so far. */
  add(input: Record<string, unknown>): { head: H; seq: number } {
    const sql = this.storage.sql;
    const known = sql.exec("SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'restore_head'").toArray();
    const row = known.length === 0 ? undefined : sql.exec("SELECT body, seq, ts_ms FROM restore_head").toArray()[0];
    if (row === undefined) throw new BackupRefused("no restore is in progress; start the restore again");
    const head = object(JSON.parse(String(row["body"])) as unknown) as unknown as H;
    const seq = whole(row["seq"]);
    exact(input, ["format", "channel", "exported_ms", "last_seq", "after", "messages"]);
    if (
      !sameChannel(input["channel"], head.channel) ||
      input["exported_ms"] !== head.exported_ms ||
      input["last_seq"] !== head.last_seq ||
      input["after"] !== seq
    )
      throw new BackupRefused("the backup part is not the next part of this restore; start the restore again");
    const run = checkMessages(input["messages"], seq, head.last_seq, head.last_ts, whole(row["ts_ms"]));
    if (run.messages.length === 0) return bad();
    insertRows(this.storage, "restore_messages", [...MESSAGE, ...MESSAGE_OPTIONAL], run.messages);
    sql.exec("UPDATE restore_head SET seq = ?, ts_ms = ?", run.seq, run.time);
    head.leases = sql
      .exec("SELECT body FROM restore_leases ORDER BY id")
      .toArray()
      .map((lease) => object(JSON.parse(String(lease["body"])) as unknown) as Row);
    return { head, seq: run.seq };
  }

  /** Move the messages of all parts into the log. The unique index of the log refuses a nonce that two parts have. */
  commit(): void {
    this.storage.sql.exec(
      `INSERT INTO messages (${COLUMNS}) SELECT ${COLUMNS} FROM restore_messages WHERE true ORDER BY seq`,
    );
  }
}
