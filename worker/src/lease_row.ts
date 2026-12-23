// Lease row storage: the SQLite schema of the lease table, its additive migration and the row reader (docs/protocol.md, sections 7 and 9); Cloudflare Durable Objects SQLite storage API docs and the SQLite ALTER TABLE ADD COLUMN docs.

import type { LogStorage } from "./log.js";
import { LEASE_KINDS, type LeaseKind } from "./protocol.js";

/** One live lease. All times are broker times in milliseconds. */
export interface LeaseRow {
  key: string;
  kind: LeaseKind;
  holder: string;
  lease_id: string;
  modules: string[];
  /** The pull request of the review lock, or the linked pull request of an issue lease (NeoTech/agent-swarm#188) or a file lease (NeoTech/agent-swarm#425), or null. */
  pr: number | null;
  /** The linked branch of an issue lease (NeoTech/agent-swarm#188), or null. */
  branch: string | null;
  taken_ms: number;
  /** The lease is live while the broker time is less than this. */
  expires_ms: number;
  /** A time that no heartbeat can pass (the review lock), or null. */
  hard_ms: number | null;
  /** The lane of a lease that the dispatcher gave, or null. */
  lane: string | null;
  /** The retry key of the dispatcher request that gave the lease, or null. It is never in an answer. */
  pick: string | null;
  /** A `file:pr/<N>` take that its holder has not confirmed: no heartbeat can pass this time (#589), or null. */
  start_ms: number | null;
}

export type ReleaseOutcome = { expired: LeaseRow[] } & (
  | { status: "released"; lease: LeaseRow }
  | { status: "not_found" }
  | { status: "not_holder"; lease: LeaseRow }
  | { status: "needs_reason"; lease: LeaseRow }
  /** The live lease of the key is not the one that the caller named (NeoTech/agent-swarm#566). */
  | { status: "changed"; lease: LeaseRow }
);

/** How a release can end the lease of a different agent: not at all, always, or only with a reason (and the caller gave none). */
export type Force = false | true | "needs_reason";

/** The columns of the lease table in INSERT order. */
export const LEASE_COLUMNS = [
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
  "branch",
  "start_ms",
] as const;

/**
 * Make the lease table, or add the columns that a table of an older broker
 * does not have. Each change only adds a column that can be null, so a row of
 * an older broker stays valid and an older broker can read the new rows.
 */
export function createLeaseTable(storage: LogStorage): void {
  const sql = storage.sql;
  sql.exec(
    "CREATE TABLE IF NOT EXISTS leases (key TEXT PRIMARY KEY, kind TEXT NOT NULL, holder TEXT NOT NULL, lease_id TEXT NOT NULL, modules TEXT NOT NULL, pr INTEGER, taken_ms INTEGER NOT NULL, expires_ms INTEGER NOT NULL, hard_ms INTEGER, lane TEXT, pick TEXT, branch TEXT, start_ms INTEGER)",
  );
  const columns = new Set(
    sql
      .exec("PRAGMA table_info(leases)")
      .toArray()
      .map((row) => row["name"]),
  );
  // The branch link of NeoTech/agent-swarm#188.
  if (!columns.has("branch")) sql.exec("ALTER TABLE leases ADD COLUMN branch TEXT");
  // The start limit of NeoTech/agent-swarm#589.
  if (!columns.has("start_ms")) sql.exec("ALTER TABLE leases ADD COLUMN start_ms INTEGER");
  sql.exec("CREATE INDEX IF NOT EXISTS leases_expiry ON leases (expires_ms)");
  sql.exec("CREATE INDEX IF NOT EXISTS leases_holder ON leases (holder)");
}

function text(row: Record<string, unknown>, column: string): string {
  const value = row[column];
  if (typeof value !== "string") throw new Error(`lease storage: column ${column} is not text`);
  return value;
}

export function whole(row: Record<string, unknown>, column: string): number {
  const value = row[column];
  if (typeof value !== "number" || !Number.isSafeInteger(value)) {
    throw new Error(`lease storage: column ${column} is not a whole number`);
  }
  return value;
}

function textOrNull(row: Record<string, unknown>, column: string): string | null {
  // A row that a query read without the column has no branch.
  return row[column] === null || row[column] === undefined ? null : text(row, column);
}

export function wholeOrNull(row: Record<string, unknown>, column: string): number | null {
  return row[column] === null ? null : whole(row, column);
}

export function toLease(row: Record<string, unknown>): LeaseRow {
  const kind = LEASE_KINDS.find((known) => known === row["kind"]);
  if (kind === undefined) throw new Error("lease storage: unknown lease kind");
  const modules: unknown = JSON.parse(text(row, "modules"));
  if (!Array.isArray(modules) || !modules.every((item): item is string => typeof item === "string")) {
    throw new Error("lease storage: the modules are not a list of text");
  }
  return {
    key: text(row, "key"),
    kind,
    holder: text(row, "holder"),
    lease_id: text(row, "lease_id"),
    modules,
    pr: wholeOrNull(row, "pr"),
    branch: textOrNull(row, "branch"),
    taken_ms: whole(row, "taken_ms"),
    expires_ms: whole(row, "expires_ms"),
    hard_ms: wholeOrNull(row, "hard_ms"),
    lane: textOrNull(row, "lane"),
    pick: textOrNull(row, "pick"),
    // A row of a query without the column has no start limit.
    start_ms: row["start_ms"] === undefined ? null : wholeOrNull(row, "start_ms"),
  };
}
