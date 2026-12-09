// Console session suspension of NeoTech/agent-swarm#303: a failed or unavailable GitHub permission check holds the session and a good check frees it (Durable Objects SQLite storage).

import type { AuditLog } from "./audit.js";
import type { LogStorage } from "./log.js";

/** The actor of a suspension and a resumption that the permission check makes. */
export const CHECK_ACTOR = "broker (GitHub permission check)";
/** A suspended session checks GitHub again at its next request, at most once in this time. */
export const SUSPEND_RETRY_MS = 60_000;

/**
 * What the person can do about a suspension. Each text ends with a full stop.
 * `--refresh` renews the stored sign-in (#381). If it must sign in again, it
 * replaces the suspended session, so it does not stay and count against the
 * token limit of the agent.
 */
export const HINT = {
  wait: "No action is necessary: the session resumes after the next good GitHub check.",
  access:
    "Ask a repository admin to give back the access, or a broker admin to put the login on the console allow-list again: the session resumes after the next good GitHub check, with no new sign-in.",
  signIn:
    "Run 'coor login --console --refresh': it renews the sign-in, and only if GitHub refuses that it signs in again and the new session replaces this one.",
  operator:
    "Ask the broker operator to set the GitHub app of the Worker: the session resumes after the next good check.",
} as const;

/** One suspended session. */
export interface Hold {
  reason: string;
  hint: string;
  since_ms: number;
}

const TARGET = (id: string) => `token ${id} (console)`;

export class ConsoleSuspensions {
  constructor(
    private readonly storage: LogStorage,
    private readonly audit: AuditLog,
  ) {
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS console_suspended (token_id TEXT PRIMARY KEY, reason TEXT NOT NULL, hint TEXT NOT NULL, since_ms INTEGER NOT NULL)",
    );
  }

  /** The suspension of a session, or undefined for a session that is not suspended. */
  hold(id: string): Hold | undefined {
    const row = this.storage.sql
      .exec("SELECT reason, hint, since_ms FROM console_suspended WHERE token_id = ?", id)
      .toArray()[0];
    if (row === undefined) return undefined;
    return { reason: String(row["reason"]), hint: String(row["hint"]), since_ms: Number(row["since_ms"]) };
  }

  /** Each suspension of a token that is not revoked, by token id, for the token list. */
  all(): Map<string, Hold> {
    const out = new Map<string, Hold>();
    for (const row of this.storage.sql
      .exec(
        "SELECT s.token_id, s.reason, s.hint, s.since_ms FROM console_suspended s JOIN tokens t ON t.id = s.token_id WHERE t.revoked_ms IS NULL",
      )
      .toArray())
      out.set(String(row["token_id"]), {
        reason: String(row["reason"]),
        hint: String(row["hint"]),
        since_ms: Number(row["since_ms"]),
      });
    return out;
  }

  /** Remove the rows of tokens that the token table no longer keeps. */
  prune(): void {
    this.storage.sql.exec("DELETE FROM console_suspended WHERE token_id NOT IN (SELECT id FROM tokens)");
  }

  /**
   * Suspend a session for `reason`. The row and the audit entry commit
   * together. A session that is already suspended for the same reason writes
   * no new entry, so a long outage does not fill the audit history.
   */
  suspend(id: string, channel: string, reason: string, hint: string, now: number): void {
    const line = this.storage.transactionSync(() => {
      const held = this.hold(id);
      if (held?.reason === reason) return undefined;
      this.storage.sql.exec(
        "INSERT INTO console_suspended VALUES (?, ?, ?, ?) ON CONFLICT(token_id) DO UPDATE SET reason = excluded.reason, hint = excluded.hint",
        id,
        reason,
        hint,
        now,
      );
      return this.audit.record(CHECK_ACTOR, "console_suspend", TARGET(id), reason, now, { channel, token_ids: [id] });
    });
    if (line !== undefined) console.log(line);
  }

  /** Resume a suspended session after a good check. Nothing happens for a session that is not suspended. */
  resume(id: string, channel: string, now: number): void {
    const line = this.storage.transactionSync(() => {
      const held = this.hold(id);
      if (held === undefined) return undefined;
      this.storage.sql.exec("DELETE FROM console_suspended WHERE token_id = ?", id);
      const why = `GitHub confirmed the permission; suspended since ${new Date(held.since_ms).toISOString()}: ${held.reason}`;
      return this.audit.record(CHECK_ACTOR, "console_resume", TARGET(id), why, now, { channel, token_ids: [id] });
    });
    if (line !== undefined) console.log(line);
  }
}
