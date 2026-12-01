// Lease table on SQLite: at most one holder for each key, expiry from the broker clock only, the 90-minute review limit (docs/protocol.md, sections 7 to 9); Cloudflare Durable Objects SQLite storage API docs.

import { Metrics } from "./metrics.js";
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
  /** The lane of a lease that the dispatcher gave, or null. */
  lane: string | null;
  /** The retry key of the dispatcher request that gave the lease, or null. It is never in an answer. */
  pick: string | null;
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

/** One dispatcher request: the candidates in pick order (worker/src/next_rules.ts). */
export interface NextRequest {
  holder: string;
  candidates: readonly { issue: number; lane: string }[];
  limits: Readonly<Record<string, number>>;
  used: Readonly<Record<string, number>>;
  nonce: string;
}

export type NextOutcome = { expired: LeaseRow[] } & (
  | { status: "taken"; lease: LeaseRow }
  /** A request with this retry key already gave this lease to the caller. */
  | { status: "repeat"; lease: LeaseRow }
  /** No candidate is free: the issue numbers that have a lease, and those whose lane is full. */
  | { status: "none"; leased: number[]; laneFull: number[] }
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

function textOrNull(row: Record<string, unknown>, column: string): string | null {
  return row[column] === null ? null : text(row, column);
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
    lane: textOrNull(row, "lane"),
    pick: textOrNull(row, "pick"),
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
  private readonly metrics: Metrics;
  constructor(
    private readonly storage: LogStorage,
    private readonly times: LeaseTimes,
    private readonly newId: () => string,
  ) {
    this.metrics = new Metrics(storage);
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS leases (key TEXT PRIMARY KEY, kind TEXT NOT NULL, holder TEXT NOT NULL, lease_id TEXT NOT NULL, modules TEXT NOT NULL, pr INTEGER, taken_ms INTEGER NOT NULL, expires_ms INTEGER NOT NULL, hard_ms INTEGER, lane TEXT, pick TEXT)",
    );
    storage.sql.exec("CREATE INDEX IF NOT EXISTS leases_expiry ON leases (expires_ms)");
    storage.sql.exec("CREATE INDEX IF NOT EXISTS leases_holder ON leases (holder)");
  }

  private rows(query: string, ...bindings: (string | number | null)[]): LeaseRow[] {
    return this.storage.sql
      .exec(query, ...bindings)
      .toArray()
      .map(toLease);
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
      for (const lease of expired) {
        this.metrics.count("lease.expired", now);
        this.metrics.hold(
          lease.key.startsWith("issue:") && lease.kind === "review" ? "review_issue" : lease.kind,
          lease.expires_ms - lease.taken_ms,
          now,
        );
      }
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
        if (held.holder !== request.holder) {
          this.metrics.count("lease.refused", now);
          return { expired, status: "held", lease: held };
        }
        // An empty module list on a second take means "no change".
        const sameModules = request.modules.length === 0 || sameList(request.modules, held.modules);
        if (held.kind !== request.kind || held.pr !== request.pr || !sameModules) {
          return { expired, status: "differs", lease: held };
        }
        const lease = { ...held, expires_ms: this.renewed(held, now) };
        sql.exec("UPDATE leases SET expires_ms = ? WHERE key = ?", lease.expires_ms, lease.key);
        this.metrics.count("lease.renew", now);
        return { expired, status: "renewed", lease };
      }
      const count = sql.exec("SELECT COUNT(*) AS n FROM leases").toArray()[0];
      if (count === undefined || whole(count, "n") >= MAX_LEASES) return { expired, status: "full" };
      const hard = request.key === "review" ? now + this.times.reviewLimitMs : null;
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
        lane: null,
        pick: null,
      };
      // The module warning is between issue leases of different agents.
      const overlap =
        lease.modules.length === 0 || !lease.key.startsWith("issue:")
          ? []
          : this.rows(
              "SELECT * FROM leases WHERE holder <> ? AND key LIKE 'issue:%' ORDER BY key",
              lease.holder,
            ).filter((other) => overlappingModules(lease.modules, other.modules).length > 0);
      this.insert(lease);
      this.metrics.count("lease.take", now);
      return { expired, status: "taken", lease, overlap };
    });
  }

  /** A plain INSERT: if a lease of this key were in the table, the primary key refuses the write. */
  private insert(lease: LeaseRow): void {
    this.storage.sql.exec(
      "INSERT INTO leases (key, kind, holder, lease_id, modules, pr, taken_ms, expires_ms, hard_ms, lane, pick) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
      lease.key,
      lease.kind,
      lease.holder,
      lease.lease_id,
      JSON.stringify(lease.modules),
      lease.pr,
      lease.taken_ms,
      lease.expires_ms,
      lease.hard_ms,
      lease.lane,
      lease.pick,
    );
  }

  /**
   * The dispatcher: give the caller the first candidate that has no lease and
   * whose lane has a free slot. The reads and the INSERT are one transaction
   * with no wait, so two callers cannot get the same issue and a lane cannot
   * pass its limit. A lane slot is in use for each live lease with that lane,
   * and for each slot that the caller counted on GitHub (`used`).
   */
  next(request: NextRequest, now: number): NextOutcome {
    return this.storage.transactionSync((): NextOutcome => {
      const expired = this.expire(now);
      // A request that is sent again after a lost answer gets the lease of the first attempt.
      const repeat = this.rows("SELECT * FROM leases WHERE holder = ? AND pick = ?", request.holder, request.nonce)[0];
      if (repeat !== undefined) return { expired, status: "repeat", lease: repeat };
      const live = this.rows("SELECT * FROM leases");
      const taken = new Set(live.map((lease) => lease.key));
      const inLane = new Map<string, number>();
      for (const lease of live) {
        if (lease.lane !== null) inLane.set(lease.lane, (inLane.get(lease.lane) ?? 0) + 1);
      }
      const leased: number[] = [];
      const laneFull: number[] = [];
      for (const candidate of request.candidates) {
        const key = `issue:${candidate.issue}`;
        if (taken.has(key)) {
          leased.push(candidate.issue);
          continue;
        }
        // An own-property read: a lane name such as "constructor" must not find a method of the object.
        const count = (map: Readonly<Record<string, number>>): number | undefined =>
          Object.hasOwn(map, candidate.lane) ? map[candidate.lane] : undefined;
        const limit = count(request.limits);
        const slots = (inLane.get(candidate.lane) ?? 0) + (count(request.used) ?? 0);
        if (limit !== undefined && slots >= limit) {
          laneFull.push(candidate.issue);
          continue;
        }
        if (live.length >= MAX_LEASES) return { expired, status: "full" };
        const lease: LeaseRow = {
          key,
          kind: "work",
          holder: request.holder,
          lease_id: this.newId(),
          modules: [],
          pr: null,
          taken_ms: now,
          expires_ms: now + this.times.ttlMs,
          hard_ms: null,
          lane: candidate.lane,
          pick: request.nonce,
        };
        this.insert(lease);
        this.metrics.count("lease.take", now);
        return { expired, status: "taken", lease };
      }
      return { expired, status: "none", leased, laneFull };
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
      this.metrics.count("lease.release", now);
      this.metrics.hold(
        lease.key.startsWith("issue:") && lease.kind === "review" ? "review_issue" : lease.kind,
        now - lease.taken_ms,
        now,
      );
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
      if (leases.length > 0) this.metrics.count("lease.renew", now, leases.length);
      return { expired, leases };
    });
  }
}
