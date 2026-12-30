// Channel message log on SQLite: sequence numbers, the nonce retry key, replay and 14-day retention by docs/protocol.md (sections 5 and 6); Cloudflare Durable Objects SQLite storage API docs.

import {
  type Envelope,
  type LeaseInfo,
  MESSAGE_KINDS,
  type MessageKind,
  PROTOCOL_VERSION,
  RETENTION_MS,
} from "./protocol.js";
import { isAgentId } from "./validate.js";
import { kindVersion } from "./kinds.js";
import { repairSequence, repairTimes } from "./log_limits.js";
import { Metrics } from "./metrics.js";
import { UnstorableText } from "./stored_text.js";
import { holdsToken } from "./token_rules.js";

type SqlValue = string | number | null;

/** The part of the Durable Object storage that the log uses. A test can give a different SQLite. */
export interface LogStorage {
  sql: { exec(query: string, ...bindings: SqlValue[]): { toArray(): Record<string, unknown>[] } };
  transactionSync<T>(closure: () => T): T;
}

export interface AppendInput {
  /** The channel name as the caller wrote it. The log keeps the first one. */
  channel: string;
  from: string;
  to: string;
  body: string;
  nonce: string | null;
  /** An authenticated web console user's old sender ID, used only to look up retries. */
  legacySender?: string;
  /** Only the broker writes a `lease` or an `event` message. The default is `msg`. */
  operator?: { github_id: number; login: string };
  human?: boolean;
  notify?: true;
  kind?: MessageKind;
  command?: Envelope["command"];
  /** The verified sender role of an update order (#274). Only the broker writes it. */
  authority?: Envelope["authority"];
  /** The sender can send and end a FREEZE (#523). Only the broker sets it, on a FREEZE or UNFREEZE. */
  mayFreeze?: boolean;
  reply_to?: number;
  /** The lease object of a `lease` message. */
  lease?: LeaseInfo;
  /** The event name of an `event` message. */
  event?: string;
}

export interface AppendResult {
  message: Envelope;
  /** False when the sender's nonce was already in the log and nothing was stored. */
  created: boolean;
}

export interface ReplayResult {
  messages: Envelope[];
  /** The seq of the oldest kept message, or the next seq if the log keeps none. */
  first_seq: number;
  /** The seq of the newest accepted message, or 0. */
  last_seq: number;
  gap?: { from: number; to: number };
}

function numberOf(row: Record<string, unknown> | undefined, key: string): number {
  const value = row?.[key];
  if (typeof value !== "number" || !Number.isSafeInteger(value)) {
    throw new Error(`log storage: column ${key} is not a whole number`);
  }
  return value;
}

function stringOf(row: Record<string, unknown>, key: string): string {
  const value = row[key];
  if (typeof value !== "string") {
    throw new Error(`log storage: column ${key} is not text`);
  }
  return value;
}

export class MessageLog {
  private readonly metrics: Metrics;
  constructor(private readonly storage: LogStorage) {
    this.metrics = new Metrics(storage);
    const sql = storage.sql;
    sql.exec(
      "CREATE TABLE IF NOT EXISTS messages (seq INTEGER PRIMARY KEY, ts_ms INTEGER NOT NULL, sender TEXT NOT NULL, recipient TEXT NOT NULL, body TEXT NOT NULL, nonce TEXT, kind TEXT NOT NULL DEFAULT 'msg', extra TEXT)",
    );
    // #516: the version of the kind or event when the message was written. Additive migration; an old row (NULL) is version 1.
    const columns = new Set(
      sql
        .exec("PRAGMA table_info(messages)")
        .toArray()
        .map((row) => row["name"]),
    );
    if (!columns.has("kind_v")) sql.exec("ALTER TABLE messages ADD COLUMN kind_v INTEGER");
    sql.exec("CREATE UNIQUE INDEX IF NOT EXISTS messages_nonce ON messages (sender, nonce) WHERE nonce IS NOT NULL");
    sql.exec("CREATE INDEX IF NOT EXISTS messages_ts ON messages (ts_ms)");
    sql.exec("CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, num INTEGER NOT NULL DEFAULT 0, txt TEXT)");
    repairSequence(storage);
  }

  private metaNum(key: string): number {
    const row = this.storage.sql.exec("SELECT num FROM meta WHERE key = ?", key).toArray()[0];
    return row === undefined ? 0 : numberOf(row, "num");
  }

  private setMetaNum(key: string, value: number): void {
    this.storage.sql.exec(
      "INSERT INTO meta (key, num) VALUES (?, ?) ON CONFLICT (key) DO UPDATE SET num = excluded.num",
      key,
      value,
    );
  }

  /** The channel name as the first sender wrote it, or null before the first message. */
  channelName(): string | null {
    const row = this.storage.sql.exec("SELECT txt FROM meta WHERE key = 'channel'").toArray()[0];
    return row === undefined ? null : stringOf(row, "txt");
  }

  private envelope(row: Record<string, unknown>, channel: string): Envelope {
    const kind = MESSAGE_KINDS.find((known) => known === row["kind"]);
    if (kind === undefined) throw new Error("log storage: unknown message kind");
    // #516: a row from before the kind_v column (NULL) is version 1.
    const storedVersion = row["kind_v"];
    const kindV = typeof storedVersion === "number" && storedVersion >= 1 ? storedVersion : 1;
    const message: Envelope = {
      v: PROTOCOL_VERSION,
      seq: numberOf(row, "seq"),
      ts: new Date(numberOf(row, "ts_ms")).toISOString(),
      channel,
      from: stringOf(row, "sender"),
      to: stringOf(row, "recipient"),
      kind,
      body: stringOf(row, "body"),
      kind_v: kindV,
    };
    const nonce = row["nonce"];
    if (typeof nonce === "string") message.nonce = nonce;
    // The broker wrote `extra` itself: the lease object as JSON, or the event name.
    if (kind === "lease") message.lease = JSON.parse(stringOf(row, "extra")) as LeaseInfo;
    if ((kind === "msg" || kind === "command" || kind === "ack") && typeof row["extra"] === "string") {
      const details = JSON.parse(row["extra"]) as Pick<
        Envelope,
        "operator" | "command" | "authority" | "may_freeze" | "human" | "notify" | "reply_to"
      > & {
        github_id?: number;
      };
      if (details.github_id !== undefined) message.operator = details as NonNullable<Envelope["operator"]>;
      else Object.assign(message, details);
    }
    if (kind === "event") message.event = stringOf(row, "extra");
    return message;
  }

  /** The broker time of the oldest kept message, or null. */
  oldestTs(): number | null {
    const row = this.storage.sql.exec("SELECT ts_ms FROM messages ORDER BY seq LIMIT 1").toArray()[0];
    return row === undefined ? null : numberOf(row, "ts_ms");
  }

  /** Delete each message older than the retention time. Returns the count of deleted messages. */
  purge(now: number): number {
    repairTimes(this.storage, now);
    const cutoff = now - RETENTION_MS;
    const oldest = this.oldestTs();
    if (oldest === null || oldest >= cutoff) return 0;
    return this.storage.transactionSync(() => {
      const sql = this.storage.sql;
      const rows = sql.exec("SELECT COUNT(*) AS n, MAX(seq) AS top FROM messages WHERE ts_ms < ?", cutoff).toArray();
      const count = numberOf(rows[0], "n");
      if (count === 0) return 0;
      const top = numberOf(rows[0], "top");
      // The times in the log never go down, so the old messages are one prefix of the sequence.
      sql.exec("DELETE FROM messages WHERE seq <= ?", top);
      this.setMetaNum("purged_through", Math.max(top, this.metaNum("purged_through")));
      return count;
    });
  }

  private nonceRow(from: string, nonce: string | null, now: number, legacySender?: string) {
    if (nonce === null) return undefined;
    return this.storage.sql
      .exec(
        "SELECT * FROM messages WHERE sender IN (?, ?) AND nonce = ? AND ts_ms >= ? ORDER BY seq LIMIT 1",
        from,
        legacySender ?? from,
        nonce,
        now - RETENTION_MS,
      )
      .toArray()[0];
  }

  hasNonce(from: string, nonce: string | null, now: number, legacySender?: string): boolean {
    return this.nonceRow(from, nonce, now, legacySender) !== undefined;
  }

  /**
   * Store one message and give it the next sequence number. The write is one
   * transaction: the message and the counter change together or not at all.
   */
  append(input: AppendInput, now: number): AppendResult {
    if (!isAgentId(input.from)) throw new Error("log storage: the sender is not an agent id");
    this.purge(now);
    return this.storage.transactionSync(() => {
      const sql = this.storage.sql;
      let channel = this.channelName();
      const prior = this.nonceRow(input.from, input.nonce, now, input.legacySender);
      if (prior !== undefined) {
        // The stored message is the answer (docs/protocol.md, section 6).
        // A different body or address under one nonce is a client bug:
        // say so, without the text of a message.
        if (prior["body"] !== input.body || prior["recipient"] !== input.to) {
          console.warn(
            `coor: a retry of ${input.from} used a known nonce with a different message; the stored seq ${numberOf(prior, "seq")} is the answer`,
          );
        }
        return { message: this.envelope(prior, channel ?? input.channel), created: false };
      }
      if (channel === null) {
        channel = input.channel;
        sql.exec("INSERT INTO meta (key, txt) VALUES ('channel', ?)", channel);
      }
      const last = this.metaNum("last_seq");
      if (last >= Number.MAX_SAFE_INTEGER - 1) {
        throw new Error("log storage: the sequence is at its limit");
      }
      const seq = last + 1;
      // A broker clock that goes back must not put a new message before an old one.
      const ts = Math.max(now, this.metaNum("last_ts"));
      const kind = input.kind ?? "msg";
      let extra: string | null = input.operator === undefined ? null : JSON.stringify(input.operator);
      if (
        kind === "command" ||
        input.human !== undefined ||
        input.notify !== undefined ||
        input.reply_to !== undefined ||
        input.mayFreeze === true
      ) {
        extra = JSON.stringify({
          ...(input.operator ? { operator: input.operator } : {}),
          ...(input.command ? { command: input.command } : {}),
          ...(input.authority !== undefined ? { authority: input.authority } : {}),
          ...(input.mayFreeze === true ? { may_freeze: true } : {}),
          ...(input.human !== undefined ? { human: input.human } : {}),
          ...(input.notify === true ? { notify: true } : {}),
          ...(input.reply_to !== undefined ? { reply_to: input.reply_to } : {}),
        });
      }
      if (kind === "lease") {
        if (input.lease === undefined) throw new Error("log storage: a lease message has no lease object");
        extra = JSON.stringify(input.lease);
      } else if (kind === "event") {
        if (input.event === undefined) throw new Error("log storage: an event message has no event name");
        extra = input.event;
      }
      // The last guard of the rule "no secret in the log": each text of the stored message, from a client or from the broker.
      // The Worker checks each field of a request first. This check is on the whole stored text; the request gets HTTP 400 (stored_text.ts).
      if (holdsToken(channel, input.from, input.to, input.body, input.nonce, extra)) throw new UnstorableText();
      const kindV = kindVersion(kind, input.event);
      sql.exec(
        "INSERT INTO messages (seq, ts_ms, sender, recipient, body, nonce, kind, extra, kind_v) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        seq,
        ts,
        input.from,
        input.to,
        input.body,
        input.nonce,
        kind,
        extra,
        kindV,
      );
      this.setMetaNum("last_seq", seq);
      this.setMetaNum("last_ts", ts);
      const message: Envelope = {
        v: PROTOCOL_VERSION,
        seq,
        ts: new Date(ts).toISOString(),
        channel,
        from: input.from,
        to: input.to,
        kind,
        body: input.body,
        kind_v: kindV,
      };
      if (input.operator !== undefined) message.operator = input.operator;
      if (input.human !== undefined) message.human = input.human;
      if (input.notify === true) message.notify = true;
      if (input.reply_to !== undefined) message.reply_to = input.reply_to;
      if (input.nonce !== null) message.nonce = input.nonce;
      if (kind === "lease" && input.lease !== undefined) message.lease = input.lease;
      if (kind === "event" && input.event !== undefined) message.event = input.event;
      if (input.command !== undefined) message.command = input.command;
      if (input.authority !== undefined) message.authority = input.authority;
      if (input.mayFreeze === true) message.may_freeze = true;
      if (input.reply_to !== undefined) message.reply_to = input.reply_to;
      if (kind === "msg" || kind === "command") this.metrics.count("messages.accepted", now);
      return { message, created: true };
    });
  }

  /** The latest sequence number, including after old messages are removed. */
  lastSeq(): number {
    return this.metaNum("last_seq");
  }

  /** The sequence number of the newest message that the retention deleted, or 0. */
  purgedThrough(): number {
    return this.metaNum("purged_through");
  }

  /** The count of kept messages with a seq larger than `after`. */
  countAfter(after: number): number {
    const rows = this.storage.sql.exec("SELECT COUNT(*) AS n FROM messages WHERE seq > ?", after).toArray();
    return numberOf(rows[0], "n");
  }

  /** The kept messages with a seq larger than `after`, in order, at most `limit`. */
  replay(after: number, limit: number, now: number): ReplayResult {
    this.purge(now);
    const channel = this.channelName() ?? "";
    const rows = this.storage.sql
      .exec("SELECT * FROM messages WHERE seq > ? ORDER BY seq LIMIT ?", after, limit)
      .toArray();
    const purged = this.metaNum("purged_through");
    const result: ReplayResult = {
      messages: rows.map((row) => this.envelope(row, channel)),
      first_seq: purged + 1,
      last_seq: this.lastSeq(),
    };
    if (after < purged) result.gap = { from: after + 1, to: purged };
    return result;
  }
}
