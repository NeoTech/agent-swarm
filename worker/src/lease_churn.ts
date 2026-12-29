// Lease churn of issue #264: the short take and release cycles of each lease key, in the Cloudflare Durable Object SQLite storage, and the churn state from the channel rules.
import type { LogStorage } from "./log.js";

/** The three churn numbers of a channel (issue #264). The queue `rules` command of an admin sets them. */
export interface ChurnRules {
  /** A key churns at this count of short cycles. */
  churn_cycles: number;
  /** Only the cycles released in this many minutes count. */
  churn_window_min: number;
  /** A hold shorter than this many minutes is short. A longer hold ends the churn. */
  churn_short_min: number;
}

export const CHURN_DEFAULTS: ChurnRules = { churn_cycles: 3, churn_window_min: 120, churn_short_min: 5 };

/** The permitted range of each churn rule (inclusive). */
export const CHURN_LIMITS: Record<keyof ChurnRules, [number, number]> = {
  churn_cycles: [2, 32],
  churn_window_min: [10, 1440],
  churn_short_min: [1, 240],
};

/** The broker keeps a cycle for the longest window, and at most this many cycles. */
const KEEP_MS = CHURN_LIMITS.churn_window_min[1] * 60_000;
const MAX_CYCLES = 2000;

/** One finished hold: a take and its release. */
export interface Cycle {
  key: string;
  holder: string;
  taken_ms: number;
  released_ms: number;
  reason: string | null;
}

/** One churning key, as the console snapshot sends it. */
export interface Churn {
  key: string;
  cycles: number;
  agents: string[];
  last_ms: number;
  last_reason: string | null;
  /** Each distinct reason of the counted cycles and its count, the most frequent first. */
  reasons: { reason: string; count: number }[];
}

/** The churn rules of a channel: each rule that the admin did not set has its default. */
export function churnRules(rules: Partial<ChurnRules> | undefined): ChurnRules {
  const value = { ...CHURN_DEFAULTS };
  for (const key of Object.keys(CHURN_DEFAULTS) as (keyof ChurnRules)[]) {
    const set = rules?.[key];
    if (typeof set === "number" && isChurnRule(key, set)) value[key] = set;
  }
  return value;
}

/** True for a value of a churn rule: a whole number in its range. */
export function isChurnRule(key: keyof ChurnRules, value: unknown): value is number {
  const [low, high] = CHURN_LIMITS[key];
  return typeof value === "number" && Number.isInteger(value) && value >= low && value <= high;
}

export class LeaseCycles {
  constructor(private readonly storage: LogStorage) {
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS lease_cycles (key TEXT NOT NULL, holder TEXT NOT NULL, taken_ms INTEGER NOT NULL, released_ms INTEGER NOT NULL, reason TEXT)",
    );
    // For the clean-up and the console snapshot (#691): each release writes one row more.
    storage.sql.exec("CREATE INDEX IF NOT EXISTS lease_cycles_released ON lease_cycles (released_ms)");
  }

  /** Store one released hold. The caller runs this in the transaction of the release. */
  record(key: string, holder: string, takenMs: number, now: number, reason: string | null): void {
    const sql = this.storage.sql;
    sql.exec("INSERT INTO lease_cycles VALUES (?, ?, ?, ?, ?)", key, holder, takenMs, now, reason);
    sql.exec("DELETE FROM lease_cycles WHERE released_ms < ?", now - KEEP_MS);
    sql.exec(
      "DELETE FROM lease_cycles WHERE rowid IN (SELECT rowid FROM lease_cycles ORDER BY released_ms DESC, rowid DESC LIMIT -1 OFFSET ?)",
      MAX_CYCLES,
    );
  }

  /** The cycles that were released after `since`, oldest first. */
  list(since: number): Cycle[] {
    return this.storage.sql
      .exec(
        "SELECT key, holder, taken_ms, released_ms, reason FROM lease_cycles WHERE released_ms > ? ORDER BY released_ms, rowid",
        since,
      )
      .toArray()
      .map((row) => ({
        key: String(row["key"]),
        holder: String(row["holder"]),
        taken_ms: Number(row["taken_ms"]),
        released_ms: Number(row["released_ms"]),
        reason: typeof row["reason"] === "string" ? row["reason"] : null,
      }));
  }
}

/**
 * The churning keys. A key churns when it has `churn_cycles` or more short holds released in the last
 * `churn_window_min` minutes, after its last long hold. A live hold that is already long also ends the churn.
 * One agent or several agents count the same.
 */
export function churning(
  cycles: Cycle[],
  live: { key: unknown; taken_ms: unknown }[],
  rules: ChurnRules,
  now: number,
): Churn[] {
  const short = rules.churn_short_min * 60_000;
  const since = now - rules.churn_window_min * 60_000;
  const byKey = new Map<string, Cycle[]>();
  for (const cycle of cycles) byKey.set(cycle.key, [...(byKey.get(cycle.key) ?? []), cycle]);
  const result: Churn[] = [];
  for (const [key, list] of byKey) {
    let start = 0;
    list.forEach((cycle, index) => {
      if (cycle.released_ms - cycle.taken_ms >= short) start = index + 1;
    });
    const counted = list.slice(start).filter((cycle) => cycle.released_ms > since);
    if (counted.length < rules.churn_cycles) continue;
    const held = live.find((lease) => lease.key === key);
    if (held !== undefined && typeof held.taken_ms === "number" && now - held.taken_ms >= short) continue;
    const reasons = new Map<string, number>();
    for (const cycle of counted)
      if (cycle.reason !== null) reasons.set(cycle.reason, (reasons.get(cycle.reason) ?? 0) + 1);
    const last = counted[counted.length - 1] as Cycle;
    result.push({
      key,
      cycles: counted.length,
      agents: [...new Set(counted.map((cycle) => cycle.holder))],
      last_ms: last.released_ms,
      last_reason: last.reason,
      reasons: [...reasons]
        .map(([reason, count]) => ({ reason, count }))
        .sort((a, b) => b.count - a.count || a.reason.localeCompare(b.reason)),
    });
  }
  return result.sort((a, b) => b.last_ms - a.last_ms || a.key.localeCompare(b.key));
}
