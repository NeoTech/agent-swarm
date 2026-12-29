// The clear of one item of the Churning box (issue #332): a person or an admin hides a churning lease key until a new short cycle, in the Cloudflare Durable Object SQLite storage; routes in docs/protocol.md ("Lease churn").
import type { AuditLog } from "./audit.js";
import type { LogStorage } from "./log.js";
import { CHURN_LIMITS, type Churn, type ChurnRules, LeaseCycles, churnRules, churning } from "./lease_churn.js";
import { keyFamily } from "./lease_rules.js";
import { errorResponse } from "./protocol.js";
import type { Caller } from "./token_rules.js";
import type { WorkflowDesk } from "./workflow_desk.js";

/** A clear older than the longest churn window hides no cycle, so the broker deletes it. */
const KEEP_MS = CHURN_LIMITS.churn_window_min[1] * 60_000;
/** The most clears that one channel keeps. The oldest goes first. */
const MAX_CLEARS = 2000;

/** True when the caller may clear an item: an admin token or a person in a console with write access. An agent token never can. */
export function canClearChurn(caller: Caller): boolean {
  return caller.role === "admin" || (caller.role === "console" && caller.fullDetails !== false);
}

/** The name of the actor that the broker keeps with a clear. It has no token id. */
function actorOf(caller: Caller): string {
  return caller.agent !== "" ? caller.agent : caller.actor;
}

export class ChurnClears {
  constructor(private readonly storage: LogStorage) {
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS churn_clears (key TEXT PRIMARY KEY, cleared_ms INTEGER NOT NULL, through_ms INTEGER NOT NULL, by TEXT NOT NULL)",
    );
  }

  /**
   * Store one clear. `through` is the release time of the last counted cycle of the item: the clear hides
   * the cycles up to it, so a cycle released later (also in the same millisecond as the clear) shows the
   * key again. A new clear of the same key replaces the old one.
   */
  record(key: string, through: number, by: string, now: number): void {
    const sql = this.storage.sql;
    sql.exec(
      "INSERT INTO churn_clears VALUES (?, ?, ?, ?) ON CONFLICT(key) DO UPDATE SET cleared_ms = excluded.cleared_ms, through_ms = excluded.through_ms, by = excluded.by",
      key,
      now,
      through,
      by,
    );
    sql.exec("DELETE FROM churn_clears WHERE cleared_ms < ?", now - KEEP_MS);
    sql.exec(
      "DELETE FROM churn_clears WHERE key NOT IN (SELECT key FROM churn_clears ORDER BY cleared_ms DESC, key LIMIT ?)",
      MAX_CLEARS,
    );
  }

  /** For each cleared key: the release time of the last cycle that its clear hides. */
  through(): Map<string, number> {
    const rows = this.storage.sql.exec("SELECT key, through_ms FROM churn_clears").toArray();
    return new Map(rows.map((row) => [String(row["key"]), Number(row["through_ms"])]));
  }
}

/** The items of the Churning box now: the churn rule, then each key without a new cycle after its clear. */
export function churnBox(
  storage: LogStorage,
  live: { key: unknown; taken_ms: unknown }[],
  rules: Partial<ChurnRules> | undefined,
  now: number,
): Churn[] {
  const cleared = new ChurnClears(storage).through();
  const set = churnRules(rules);
  // A cycle before the window never counts, and a long one there only ends a churn that is older still.
  const cycles = new LeaseCycles(storage).list(now - set.churn_window_min * 60_000);
  return churning(cycles, live, set, now).filter((item) => item.last_ms > (cleared.get(item.key) ?? -Infinity));
}

function liveLeases(storage: LogStorage, now: number): { key: unknown; taken_ms: unknown }[] {
  return storage.sql
    .exec("SELECT key, taken_ms FROM leases WHERE expires_ms > ?", now)
    .toArray()
    .map((row) => ({ key: row["key"], taken_ms: row["taken_ms"] }));
}

/**
 * The internal churn routes. `/churn/list` answers the items of the box. `/churn/clear` takes
 * `{"key": "<lease key>"}`: an item of the box leaves it and the broker keeps the time and the actor.
 * A key that is not in the box changes nothing (`cleared: false`).
 */
export function serveChurn(
  path: string,
  value: unknown,
  caller: Caller,
  now: number,
  storage: LogStorage,
  workflow: WorkflowDesk,
  audit: AuditLog,
): Response {
  const rules = (workflow.snapshot() as { rules?: Partial<ChurnRules> }).rules;
  if (path === "/churn/list")
    return Response.json(
      { broker_time: now, churn: churnBox(storage, liveLeases(storage, now), rules, now) },
      { headers: { "Cache-Control": "no-store" } },
    );
  if (path !== "/churn/clear") return errorResponse(404, "not_found", "unknown route");
  if (!canClearChurn(caller))
    return errorResponse(403, "forbidden", "only an admin token or a person in the console can clear a churn item");
  const fields = typeof value === "object" && value !== null && !Array.isArray(value) ? Object.keys(value) : null;
  const key = (value as { key?: unknown } | null)?.key;
  if (fields === null || fields.length !== 1 || typeof key !== "string" || keyFamily(key) === null)
    return errorResponse(400, "bad_request", 'the churn clear takes one field "key" with a lease key');
  return storage.transactionSync(() => {
    const listed = churnBox(storage, liveLeases(storage, now), rules, now).find((item) => item.key === key);
    if (listed === undefined) return Response.json({ key, cleared: false });
    const by = actorOf(caller);
    new ChurnClears(storage).record(key, listed.last_ms, by, now);
    console.log(audit.record(caller.actor, "churn_clear", key, null, now));
    return Response.json({ key, cleared: true, cleared_ms: now, by });
  });
}
