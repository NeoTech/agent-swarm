// Lease table on SQLite: at most one holder for each key, expiry from the broker clock only, the 90-minute review limit (docs/protocol.md, sections 7 to 9); Cloudflare Durable Objects SQLite storage API docs.

import type { LogStorage } from "./log.js";
import { overlappingModules } from "./lease_rules.js";
import { LEASE_KINDS, type LeaseKind, MAX_LEASES } from "./protocol.js";

/** One live lease. All times are broker times in milliseconds. */
export interface LeaseRow {
  key: string;
  kind: LeaseKind;
  holder: string;
  lease_id: string;
  modules: string[];
  pr: number | null;
  taken_ms: number;
  /** The lease is live while the broker time is less than this. */
  expires_ms: number;
  /** A time that no heartbeat can pass (the review lock), or null. */
  hard_ms: number | null;
}

export interface LeaseTimes {
  /** A lease lives this long after its take or its last heartbeat. */
  ttlMs: number;
  /** The review lock lives at most this long after its take. */
  reviewLimitMs: number;
}

export interface TakeRequest {
  key: string;
  kind: LeaseKind;
  holder: string;
  modules: string[];
  pr: number | null;
}

/** Each answer lists the leases that the call found expired and deleted. */
export type TakeOutcome = { expired: LeaseRow[] } & (
  | { status: "taken"; lease: LeaseRow; overlap: LeaseRow[] }
  | { status: "renewed"; lease: LeaseRow }
  /** A different agent holds the key. */
  | { status: "held"; lease: LeaseRow }
  /** The caller holds the key with a different kind, pull request or module list. */
  | { status: "differs"; lease: LeaseRow }
  | { status: "full" }
);

export type ReleaseOutcome = { expired: LeaseRow[] } & (
  | { status: "released"; lease: LeaseRow }
  | { status: "not_found" }
  | { status: "not_holder"; lease: LeaseRow }
  | { status: "needs_reason"; lease: LeaseRow }
);

/** How a release can end the lease of a different agent: not at all, always, or only with a reason (and the caller gave none). */
export type Force = false | true | "needs_reason";

function text(row: Record<string, unknown>, column: string): string {
  const value = row[column];
  if (typeof value !== "string") throw new Error(`lease storage: column ${column} is not text`);
  return value;
}

function whole(row: Record<string, unknown>, column: string): number {
  const value = row[column];
  if (typeof value !== "number" || !Number.isSafeInteger(value)) {
    throw new Error(`lease storage: column ${column} is not a whole number`);
  }
  return value;
}

function wholeOrNull(row: Record<string, unknown>, column: string): number | null {
  return row[column] === null ? null : whole(row, column);
}

function toLease(row: Record<string, unknown>): LeaseRow {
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
    taken_ms: whole(row, "taken_ms"),
    expires_ms: whole(row, "expires_ms"),
    hard_ms: wholeOrNull(row, "hard_ms"),
  };
}

function sameList(a: readonly string[], b: readonly string[]): boolean {
  return a.length === b.length && a.every((item, index) => item === b[index]);
}

/**
 * The leases of one channel. The primary key of the table is the lease key,
 * so the storage cannot hold two leases of one key. Each method gets `now`
 * from the broker clock. Each method first deletes the expired leases, so a
 * late alarm cannot make an expired lease count as live.
 */
export class LeaseTable {
  constructor(
    private readonly storage: LogStorage,
    private readonly times: LeaseTimes,
    private readonly newId: () => string,
  ) {
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS leases (key TEXT PRIMARY KEY, kind TEXT NOT NULL, holder TEXT NOT NULL, lease_id TEXT NOT NULL, modules TEXT NOT NULL, pr INTEGER, taken_ms INTEGER NOT NULL, expires_ms INTEGER NOT NULL, hard_ms INTEGER)",
    );
    storage.sql.exec("CREATE INDEX IF NOT EXISTS leases_expiry ON leases (expires_ms)");
    storage.sql.exec("CREATE INDEX IF NOT EXISTS leases_holder ON leases (holder)");
  }

  private rows(query: string, ...bindings: (string | number | null)[]): LeaseRow[] {
    return this.storage.sql.exec(query, ...bindings).toArray().map(toLease);
  }

  /** The new expiry of a renewed lease: never earlier than the old one, never later than the hard limit. */
  private renewed(lease: LeaseRow, now: number): number {
    const next = Math.max(lease.expires_ms, now + this.times.ttlMs);
    return lease.hard_ms === null ? next : Math.min(next, lease.hard_ms);
  }

  /** Delete each lease whose time is over. Returns the deleted leases, the earliest first. */
  expire(now: number): LeaseRow[] {
    return this.storage.transactionSync(() => {
      const expired = this.rows("SELECT * FROM leases WHERE expires_ms <= ? ORDER BY expires_ms, key", now);
      if (expired.length > 0) this.storage.sql.exec("DELETE FROM leases WHERE expires_ms <= ?", now);
      return expired;
    });
  }

  /** The earliest expiry time of a lease, or null if there is no lease. */
  nextExpiry(): number | null {
    const row = this.storage.sql.exec("SELECT MIN(expires_ms) AS t FROM leases").toArray()[0];
    return row === undefined ? null : wholeOrNull(row, "t");
  }

  /** The live leases in key order. */
  list(now: number): { expired: LeaseRow[]; leases: LeaseRow[] } {
    return this.storage.transactionSync(() => {
      const expired = this.expire(now);
      return { expired, leases: this.rows("SELECT * FROM leases ORDER BY key") };
    });
  }

  /** Take a free key, or renew the lease that the caller already holds. */
  take(request: TakeRequest, now: number): TakeOutcome {
    return this.storage.transactionSync((): TakeOutcome => {
      const sql = this.storage.sql;
      const expired = this.expire(now);
      const held = this.rows("SELECT * FROM leases WHERE key = ?", request.key)[0];
      if (held !== undefined) {
        if (held.holder !== request.holder) return { expired, status: "held", lease: held };
        // An empty module list on a second take means "no change".
        const sameModules = request.modules.length === 0 || sameList(request.modules, held.modules);
        if (held.kind !== request.kind || held.pr !== request.pr || !sameModules) {
          return { expired, status: "differs", lease: held };
        }
        const lease = { ...held, expires_ms: this.renewed(held, now) };
        sql.exec("UPDATE leases SET expires_ms = ? WHERE key = ?", lease.expires_ms, lease.key);
        return { expired, status: "renewed", lease };
      }
      const count = sql.exec("SELECT COUNT(*) AS n FROM leases").toArray()[0];
      if (count === undefined || whole(count, "n") >= MAX_LEASES) return { expired, status: "full" };
      const hard = request.kind === "review" ? now + this.times.reviewLimitMs : null;
      const lease: LeaseRow = {
        key: request.key,
        kind: request.kind,
        holder: request.holder,
        lease_id: this.newId(),
        modules: request.modules,
        pr: request.pr,
        taken_ms: now,
        expires_ms: hard === null ? now + this.times.ttlMs : Math.min(now + this.times.ttlMs, hard),
        hard_ms: hard,
      };
      // The module warning is between issue leases of different agents.
      const overlap =
        lease.modules.length === 0 || (lease.kind !== "work" && lease.kind !== "research")
          ? []
          : this.rows("SELECT * FROM leases WHERE holder <> ? AND kind IN ('work', 'research') ORDER BY key", lease.holder).filter(
              (other) => overlappingModules(lease.modules, other.modules).length > 0,
            );
      // A plain INSERT: if a lease of this key were in the table, the primary key refuses the write.
      sql.exec(
        "INSERT INTO leases (key, kind, holder, lease_id, modules, pr, taken_ms, expires_ms, hard_ms) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        lease.key,
        lease.kind,
        lease.holder,
        lease.lease_id,
        JSON.stringify(lease.modules),
        lease.pr,
        lease.taken_ms,
        lease.expires_ms,
        lease.hard_ms,
      );
      return { expired, status: "taken", lease, overlap };
    });
  }

  /** Release a lease. Only its holder can do this. */
  release(key: string, caller: string, now: number, force: Force = false): ReleaseOutcome {
    return this.storage.transactionSync((): ReleaseOutcome => {
      const expired = this.expire(now);
      const lease = this.rows("SELECT * FROM leases WHERE key = ?", key)[0];
      if (lease === undefined) return { expired, status: "not_found" };
      // `force` is the forced release of a coordinator or an admin (docs/protocol.md, section 7).
      if (lease.holder !== caller && !force) return { expired, status: "not_holder", lease };
      // The lease stays: a coordinator must say why it ends the lease of a different agent.
      if (lease.holder !== caller && force === "needs_reason") return { expired, status: "needs_reason", lease };
      this.storage.sql.exec("DELETE FROM leases WHERE key = ? AND holder = ?", key, lease.holder);
      return { expired, status: "released", lease };
    });
  }

  /** Renew each live lease of one agent. An expired lease is not made live again. */
  heartbeat(holder: string, now: number): { expired: LeaseRow[]; leases: LeaseRow[] } {
    return this.storage.transactionSync(() => {
      const expired = this.expire(now);
      const leases = this.rows("SELECT * FROM leases WHERE holder = ? ORDER BY key", holder).map((lease) => {
        const expires_ms = this.renewed(lease, now);
        if (expires_ms !== lease.expires_ms) {
          this.storage.sql.exec("UPDATE leases SET expires_ms = ? WHERE key = ?", expires_ms, lease.key);
        }
        return { ...lease, expires_ms };
      });
      return { expired, leases };
    });
  }
}
