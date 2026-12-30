// The message and lease rows of a channel snapshot: strict checks and the column lists, for worker/src/backup.ts and backup_parts.ts (issues #20 and #630); Cloudflare Durable Objects SQLite API.

import { isBridgeHolder, isBridgeLease } from "./bridge_rules.js";
import { parseChannelName } from "./channel.js";
import { githubLogin } from "./github_login.js";
import { keyFamily, parseTakeBody } from "./lease_rules.js";
import type { LogStorage } from "./log.js";
import { MAX_LEASES } from "./protocol.js";
import { holdsToken, isReason } from "./token_rules.js";
import { UPDATE_COMMAND, isAuthority, isUpdateTarget } from "./update_order.js";
import { isAgentId, isSenderId, isWellFormed, parseSendBody } from "./validate.js";

export type Cell = string | number | null;
export type Row = Record<string, Cell>;
export const MESSAGE = ["seq", "ts_ms", "sender", "recipient", "body", "nonce", "kind", "extra"];
/** A message column that a snapshot has only when it is set: a snapshot of an older broker has no kind_v (NeoTech/agent-swarm#516). */
export const MESSAGE_OPTIONAL = ["kind_v"];
export const LEASE = [
  "key",
  "kind",
  "holder",
  "lease_id",
  "modules",
  "pr",
  "taken_ms",
  "expires_ms",
  "hard_ms",
  "lane",
  "pick",
];
/** Lease columns that a snapshot has only when set: an older broker has no branch (#188) and no start limit (#589). */
export const LEASE_OPTIONAL = ["branch", "start_ms"];

/**
 * A lease holder: a `coor` agent, or a `github:<login>` holder of the bridge on a lease of the bridge form
 * (`isBridgeLease`, docs/protocol.md section 24). NeoTech/agent-swarm#214, finding 1 and review of PR 217.
 */
export function isHolder(value: string, lease: Parameters<typeof isBridgeLease>[0]): boolean {
  return isAgentId(value) || (isBridgeHolder(value) && isBridgeLease(lease));
}

export function bad(): never {
  throw new Error("invalid channel backup");
}
export function object(value: unknown): Record<string, unknown> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return bad();
  return value as Record<string, unknown>;
}
export function whole(value: unknown): number {
  if (typeof value !== "number" || !Number.isSafeInteger(value) || value < 0) return bad();
  return value;
}
export function text(value: unknown): string {
  if (typeof value !== "string" || !isWellFormed(value) || holdsToken(value)) return bad();
  return value;
}
export function exact(row: Record<string, unknown>, keys: string[]): void {
  if (Object.keys(row).length !== keys.length || !keys.every((k) => Object.hasOwn(row, k))) bad();
}
export function rows(value: unknown, fields: string[], optional: string[] = []): Row[] {
  if (!Array.isArray(value)) return bad();
  return value.map((item: unknown) => {
    const row = object(item);
    exact(row, [...fields, ...optional.filter((k) => Object.hasOwn(row, k))]);
    for (const value of Object.values(row)) {
      if (typeof value === "string") text(value);
      else if (value !== null) whole(value);
    }
    return row as Row;
  });
}

/** A checked run of messages, with the seq and the time of its last message. */
export interface Run {
  messages: Row[];
  seq: number;
  time: number;
}

/**
 * Check messages that start directly after the seq `after` (its time is `since`) and do not go past `last` and `lastTs`.
 * A complete snapshot ends at `last`; the caller checks that.
 */
export function checkMessages(value: unknown, after: number, last: number, lastTs: number, since = 0): Run {
  const messages = rows(value, MESSAGE, MESSAGE_OPTIONAL);
  let previous = after;
  let previousTime = since;
  const nonces = new Set<string>();
  for (const row of messages) {
    const seq = whole(row["seq"]),
      time = whole(row["ts_ms"]);
    if (seq !== previous + 1 || seq > last || time < previousTime || time > lastTs) return bad();
    const sender = text(row["sender"]);
    if (!isSenderId(sender)) return bad();
    const nonce = row["nonce"];
    const send = parseSendBody(
      JSON.stringify({ to: row["recipient"], body: row["body"], kind: "msg", nonce: nonce ?? "backup-check" }),
    );
    if (!send.ok) return bad();
    if (nonce !== null) {
      const key = JSON.stringify([sender, nonce]);
      if (nonces.has(key)) return bad();
      nonces.add(key);
    }
    if (row["kind_v"] !== undefined && whole(row["kind_v"]) < 1) return bad();
    const kind = row["kind"];
    if (kind === "msg" || kind === "command" || kind === "ack") {
      if (nonce === null) return bad();
      const details = row["extra"] === null ? {} : object(JSON.parse(text(row["extra"])) as unknown);
      const legacy = Object.hasOwn(details, "github_id");
      if (kind === "ack" && (legacy || details["reply_to"] === undefined)) return bad();
      const operator = legacy ? details : details["operator"];
      if (operator !== undefined) {
        const checked = object(operator);
        exact(checked, ["github_id", "login"]);
        if (whole(checked["github_id"]) === 0 || !githubLogin(checked["login"])) return bad();
      }
      if (
        !legacy &&
        Object.keys(details).some(
          (key) => !["operator", "command", "authority", "may_freeze", "human", "notify", "reply_to"].includes(key),
        )
      )
        return bad();
      // Only an update order has the broker authority stamp (#274).
      if (!legacy && details["authority"] !== undefined) {
        const order = details["command"] as { cmd?: unknown; args?: unknown } | undefined;
        if (
          kind !== "command" ||
          order?.cmd !== UPDATE_COMMAND ||
          !Array.isArray(order.args) ||
          !order.args.every((arg): arg is string => typeof arg === "string") ||
          !isUpdateTarget(order.args) ||
          !isAuthority(details["authority"])
        )
          return bad();
      }
      // The log keeps only `may_freeze: true`, on a text or a command (#523).
      if (!legacy && details["may_freeze"] !== undefined && (details["may_freeze"] !== true || kind === "ack"))
        return bad();
      // The log keeps only `notify: true` (NeoTech/agent-swarm#228).
      if (!legacy && details["notify"] !== undefined && details["notify"] !== true) return bad();
      const checked = parseSendBody(
        JSON.stringify({
          to: row["recipient"],
          body: row["body"],
          nonce,
          kind,
          ...(!legacy && details["command"] !== undefined ? { command: details["command"] } : {}),
          ...(!legacy && details["human"] !== undefined ? { human: details["human"] } : {}),
          ...(!legacy && details["notify"] !== undefined ? { notify: details["notify"] } : {}),
          ...(!legacy && details["reply_to"] !== undefined ? { reply_to: details["reply_to"] } : {}),
        }),
      );
      if (!checked.ok) return bad();
    } else if (kind === "event") {
      if (!/^[a-z][a-z0-9_]*$/.test(text(row["extra"]))) return bad();
    } else if (kind === "lease") {
      const lease = object(JSON.parse(text(row["extra"])) as unknown);
      if (
        !["take", "release", "expire"].includes(text(lease["op"])) ||
        !isHolder(text(lease["holder"]), lease as Parameters<typeof isBridgeLease>[0])
      )
        return bad();
      const take = parseTakeBody(
        JSON.stringify({
          key: lease["key"],
          kind: lease["kind"],
          modules: lease["modules"],
          ...(lease["pr"] === undefined ? {} : { pr: lease["pr"] }),
          ...(lease["branch"] === undefined ? {} : { branch: lease["branch"] }),
        }),
      );
      if (!take.ok) return bad();
      const fields = ["op", "key", "kind", "holder", "lease_id", "modules", "expires_at", "overlap"];
      if (lease["pr"] !== undefined) fields.push("pr");
      if (lease["branch"] !== undefined) fields.push("branch");
      if (lease["lane"] !== undefined) fields.push("lane");
      // A release event can have a reason (issue #264).
      if (lease["reason"] !== undefined) fields.push("reason");
      // Lease events from #82 also carry the take time and the hard limit.
      if (lease["taken_at"] !== undefined) fields.push("taken_at");
      if (lease["hard_limit"] !== undefined) fields.push("hard_limit");
      if (lease["start_limit"] !== undefined) fields.push("start_limit"); // #589
      exact(lease, fields);
      const time = (field: unknown): boolean => Number.isFinite(Date.parse(text(field)));
      if (
        !/^[A-Za-z0-9_-]{1,100}$/.test(text(lease["lease_id"])) ||
        !time(lease["expires_at"]) ||
        (lease["taken_at"] !== undefined && !time(lease["taken_at"])) ||
        (lease["hard_limit"] !== undefined && lease["hard_limit"] !== null && !time(lease["hard_limit"])) ||
        (lease["start_limit"] !== undefined && !time(lease["start_limit"]))
      )
        return bad();
      const overlap = lease["overlap"];
      if (
        !Array.isArray(overlap) ||
        overlap.length > MAX_LEASES ||
        !overlap.every((key: unknown) => keyFamily(text(key)) !== null)
      )
        return bad();
      const modules: unknown = lease["modules"];
      if (!Array.isArray(modules) || !modules.every((path: unknown) => typeof path === "string" && !holdsToken(path)))
        return bad();
      if (lease["lane"] !== undefined && !/^[a-z][a-z0-9-]{0,31}$/.test(text(lease["lane"]))) return bad();
      if (lease["reason"] !== undefined && (lease["op"] !== "release" || !isReason(lease["reason"]))) return bad();
    } else return bad();
    previous = seq;
    previousTime = time;
  }
  return { messages, seq: previous, time: previousTime };
}

/** A refusal with a text that the caller can read. It never holds snapshot content. */
export class BackupRefused extends Error {
  constructor(
    message: string,
    readonly code: "operation_refused" | "backup_too_large" = "operation_refused",
  ) {
    super(message);
  }
}

/** True if the channel name of a snapshot is a name of this channel. */
export function sameChannel(value: unknown, channel: string): boolean {
  const parsed = parseChannelName(text(value));
  const target = parseChannelName(channel);
  return parsed.ok && target.ok && parsed.key === target.key;
}

/** A stored row as a snapshot has it: an optional column is there only when it is set. */
export function stored(row: Row, optional: string[]): Row {
  return Object.fromEntries(Object.entries(row).filter(([k, v]) => !optional.includes(k) || v !== null));
}

export function insertRows(storage: LogStorage, table: string, columns: string[], list: Row[]): void {
  const query = `INSERT INTO ${table} (${columns.join(",")}) VALUES (${columns.map(() => "?").join(",")})`;
  for (const row of list) storage.sql.exec(query, ...columns.map((k) => row[k] ?? null));
}
