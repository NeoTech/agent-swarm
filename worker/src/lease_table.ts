// Lease table on SQLite: at most one holder for each key, expiry from the broker clock only, the 90-minute review limit (docs/protocol.md, sections 7 to 9); Cloudflare Durable Objects SQLite storage API docs.

import { parseSlotKey } from "./build_rules.js";
import { type FileForms, fileForms } from "./file_forms.js";
import { keyForm } from "./file_key.js";
import { Metrics } from "./metrics.js";
import type { LogStorage } from "./log.js";
import { filePrNumber, issueNumber, overlappingModules } from "./lease_rules.js";
import type { Force, ReleaseOutcome } from "./lease_row.js";
import { LEASE_COLUMNS, type LeaseRow, createLeaseTable, toLease, whole, wholeOrNull } from "./lease_row.js";
import { BUILD_LIMIT_MS, MAX_LEASES } from "./protocol.js";

import type { LeaseTimes, NextOutcome, NextRequest, TakeOutcome, TakeRequest } from "./lease_types.js";

export type { LeaseRow } from "./lease_row.js";
export type { LeaseTimes, NextOutcome, NextRequest, TakeOutcome, TakeRequest } from "./lease_types.js";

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
    createLeaseTable(storage);
  }

  private rows(query: string, ...bindings: (string | number | null)[]): LeaseRow[] {
    return this.storage.sql
      .exec(query, ...bindings)
      .toArray()
      .map(toLease);
  }

  /** The new expiry of a renewed lease: never earlier than the old one, never later than the hard limit or the start limit (#589). */
  private renewed(lease: LeaseRow, now: number): number {
    const limits = [lease.hard_ms, lease.start_ms].filter((limit) => limit !== null);
    return Math.min(Math.max(lease.expires_ms, now + this.times.ttlMs), ...limits);
  }

  /** The hard end of a new lease: the review lock and a build slot have one, no other lease has. */
  private hardLimit(key: string, now: number): number | null {
    if (key === "review") return now + this.times.reviewLimitMs;
    if (parseSlotKey(key) !== null) return now + (this.times.buildLimitMs ?? BUILD_LIMIT_MS);
    return null;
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

  /** True if `holder` has the live lease of exactly this key. */
  holds(key: string, holder: string, now: number): boolean {
    const query = "SELECT 1 FROM leases WHERE key = ? AND holder = ? AND expires_ms > ?";
    return this.storage.sql.exec(query, key, holder, now).toArray().length > 0;
  }

  /** Take a free key, or renew the lease that the caller already holds. */
  take(request: TakeRequest, now: number): TakeOutcome {
    return this.storage.transactionSync((): TakeOutcome => {
      const sql = this.storage.sql;
      const expired = this.expire(now);
      const held = this.rows("SELECT * FROM leases WHERE key = ?", request.key)[0];
      if (held === undefined && request.started === true) return { expired, status: "not_found" };
      if (held !== undefined) {
        if (held.holder !== request.holder) {
          this.metrics.count("lease.refused", now);
          return { expired, status: "held", lease: held };
        }
        // An empty module list on a second take means "no change".
        const sameModules = request.modules.length === 0 || sameList(request.modules, held.modules);
        // The pull request of the review lock is its identity. That of an issue or file lease is a link that the holder can change.
        const samePr = held.key !== "review" || held.pr === request.pr;
        if (held.kind !== request.kind || !samePr || !sameModules) {
          return { expired, status: "differs", lease: held };
        }
        const exact = request.exactLink === true;
        const branch = exact ? (request.branch ?? null) : (request.branch ?? held.branch);
        const wanted = held.key === "review" ? held.pr : exact ? request.pr : (request.pr ?? held.pr);
        const { pr, conflict } = this.link(request, wanted, held);
        if (conflict !== undefined) {
          this.metrics.count("lease.refused", now);
          return { expired, status: "held", lease: conflict };
        }
        // The confirmation of #589 ends the start limit. A second take with a start limit does not move it.
        const started = request.started === true && held.start_ms !== null;
        const kept = started ? { ...held, start_ms: null } : held;
        const lease = { ...kept, branch, pr, expires_ms: this.renewed(kept, now) };
        const linked = branch !== held.branch || pr !== held.pr;
        sql.exec(
          "UPDATE leases SET expires_ms = ?, branch = ?, pr = ?, start_ms = ? WHERE key = ?",
          lease.expires_ms,
          lease.branch,
          lease.pr,
          lease.start_ms,
          lease.key,
        );
        this.metrics.count("lease.renew", now);
        return { expired, status: started ? "started" : linked ? "linked" : "renewed", lease };
      }
      const { pr, conflict } = this.link(request, request.pr);
      if (conflict !== undefined) {
        this.metrics.count("lease.refused", now);
        return { expired, status: "held", lease: conflict };
      }
      const count = sql.exec("SELECT COUNT(*) AS n FROM leases").toArray()[0];
      if (count === undefined || whole(count, "n") >= MAX_LEASES) return { expired, status: "full" };
      const hard = this.hardLimit(request.key, now);
      const start = request.startWithinMs == null ? null : now + request.startWithinMs;
      const lease: LeaseRow = {
        key: request.key,
        kind: request.kind,
        holder: request.holder,
        lease_id: this.newId(),
        modules: request.modules,
        pr,
        branch: request.branch ?? null,
        taken_ms: now,
        expires_ms: Math.min(now + this.times.ttlMs, ...[hard, start].filter((limit) => limit !== null)),
        hard_ms: hard,
        lane: null,
        pick: null,
        start_ms: start,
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

  /**
   * Mutual exclusion between a PR driver lease (`file:pr/<N>`) and an issue
   * lease (`issue:<N>`) or any lease linked to pull request `<N>` of another holder,
   * and between two spellings of one `file:` key (`keyForm`). A build slot has one spelling.
   */
  private conflicts(holder: string, key: string, pr: number | null, others?: FileForms): LeaseRow[] {
    const form = keyForm(key);
    const filePr = filePrNumber(form);
    const issue = issueNumber(key);
    const linked =
      filePr === null
        ? []
        : this.rows(
            "SELECT * FROM leases WHERE holder <> ? AND (key = ? OR pr = ?) ORDER BY key",
            holder,
            `issue:${filePr}`,
            filePr,
          );
    const forms = [issue, pr].filter((n) => n !== null).map((n) => `file:pr/${n}`);
    if (form.startsWith("file:") && parseSlotKey(key) === null) forms.push(form);
    if (forms.length === 0) return linked;
    const known = others ?? fileForms(this.storage.sql, holder);
    const files = [...new Set(forms)]
      .flatMap((one) => known.get(one) ?? [])
      .sort()
      .flatMap((other) => this.rows("SELECT * FROM leases WHERE key = ?", other));
    return [...linked, ...files];
  }

  /**
   * The older lease that stops a renewal of `held`. A broker of an older version could store two leases that
   * exclude each other: the first one taken stays, and the other one ends at its expiry. The same is true for the
   * build slots of one holder: an agent has one slot (docs/protocol.md, section 30).
   */
  private older(held: LeaseRow, link: number | null = held.pr, others?: FileForms): LeaseRow | undefined {
    const current = this.conflicts(held.holder, held.key, held.pr, others);
    const stored = new Set(current.map((other) => other.key));
    const before = (other: LeaseRow): boolean =>
      other.taken_ms < held.taken_ms || (other.taken_ms === held.taken_ms && other.key < held.key);
    const slots =
      parseSlotKey(held.key) === null
        ? []
        : this.rows("SELECT * FROM leases WHERE holder = ? AND key LIKE 'file:build/%' ORDER BY key", held.holder);
    const slot = slots.find((other) => parseSlotKey(other.key) !== null && before(other));
    if (slot !== undefined) return slot;
    // A conflict that the lease has already is a stored pair: the older lease stays. A conflict of a new link refuses it.
    const wanted = link === held.pr ? current : this.conflicts(held.holder, held.key, link, others);
    return wanted.find((other) => !stored.has(other.key) || before(other));
  }

  /**
   * The pull request link of a take and the lease that refuses it. The bridge renews only by a take with the full
   * link, so a link that conflicts is left out there: the issue lease must not end (docs/protocol.md, section 24).
   */
  private link(
    request: TakeRequest,
    pr: number | null,
    held?: LeaseRow,
  ): { pr: number | null; conflict: LeaseRow | undefined } {
    const blocker = (link: number | null): LeaseRow | undefined =>
      held !== undefined ? this.older(held, link) : this.conflicts(request.holder, request.key, link)[0];
    const conflict = blocker(pr);
    if (conflict !== undefined && request.exactLink === true && pr !== null && blocker(null) === undefined)
      return { pr: null, conflict: undefined };
    return { pr, conflict };
  }

  /** A plain INSERT: if a lease of this key were in the table, the primary key refuses the write. */
  private insert(lease: LeaseRow): void {
    this.storage.sql.exec(
      `INSERT INTO leases (${LEASE_COLUMNS.join(", ")}) VALUES (${LEASE_COLUMNS.map(() => "?").join(", ")})`,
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
      lease.branch,
      lease.start_ms,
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
      const prHolders = new Map<number, string>();
      const inLane = new Map<string, number>();
      for (const lease of live) {
        if (lease.lane !== null) inLane.set(lease.lane, (inLane.get(lease.lane) ?? 0) + 1);
        const pr = filePrNumber(keyForm(lease.key));
        if (pr !== null) prHolders.set(pr, lease.holder);
      }
      const leased: number[] = [];
      const laneFull: number[] = [];
      for (const candidate of request.candidates) {
        const key = `issue:${candidate.issue}`;
        const prHolder = prHolders.get(candidate.issue);
        if (taken.has(key) || (prHolder !== undefined && prHolder !== request.holder)) {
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
          branch: null,
          taken_ms: now,
          expires_ms: now + this.times.ttlMs,
          hard_ms: null,
          lane: candidate.lane,
          pick: request.nonce,
          start_ms: null,
        };
        this.insert(lease);
        this.metrics.count("lease.take", now);
        return { expired, status: "taken", lease };
      }
      return { expired, status: "none", leased, laneFull };
    });
  }

  /**
   * Release a lease. Only its holder can do this. With `leaseId`, only the
   * lease with that id is deleted: the comparison and the DELETE are one
   * transaction, so a late or repeated release cannot end a newer lease of
   * the key, whatever the role of the caller (NeoTech/agent-swarm#566).
   */
  release(
    key: string,
    caller: string,
    now: number,
    force: Force = false,
    leaseId: string | null = null,
  ): ReleaseOutcome {
    return this.storage.transactionSync((): ReleaseOutcome => {
      const expired = this.expire(now);
      const lease = this.rows("SELECT * FROM leases WHERE key = ?", key)[0];
      if (lease === undefined) return { expired, status: "not_found" };
      if (leaseId !== null && lease.lease_id !== leaseId) return { expired, status: "changed", lease };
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

  /** Renew each live lease of one agent, except one that an older lease excludes. An expired lease is not made live again. */
  heartbeat(holder: string, now: number): { expired: LeaseRow[]; leases: LeaseRow[] } {
    return this.storage.transactionSync(() => {
      const expired = this.expire(now);
      let renewed = 0;
      const own = this.rows("SELECT * FROM leases WHERE holder = ? ORDER BY key", holder);
      if (own.length === 0) return { expired, leases: own };
      // The loop changes no key and no holder, so the forms stay correct.
      const others = fileForms(this.storage.sql, holder);
      const leases = own.map((lease) => {
        if (this.older(lease, lease.pr, others) !== undefined) {
          this.metrics.count("lease.refused", now);
          return lease;
        }
        renewed += 1;
        const expires_ms = this.renewed(lease, now);
        if (expires_ms !== lease.expires_ms) {
          this.storage.sql.exec("UPDATE leases SET expires_ms = ? WHERE key = ?", expires_ms, lease.key);
        }
        return { ...lease, expires_ms };
      });
      if (renewed > 0) this.metrics.count("lease.renew", now, renewed);
      return { expired, leases };
    });
  }
}
