// Console session life: last use, the 30-day idle limit and the GitHub permission check of NeoTech/agent-swarm#154 and #303 (Durable Objects SQLite storage, GitHub REST repository permissions).

import type { AuditLog } from "./audit.js";
import { SEAL_KEY_RE, isSeal, parseGrant, unseal } from "./console_seal.js";
import { type Outcome, REASON, type Renew, renewIfDue, renewThrottled } from "./console_renew.js";
import { consolePermits, consoleRefusalText, ensureConsoleAllow } from "./console_allow.js";
import { CHECK_ACTOR, ConsoleSuspensions, HINT, type Hold, SUSPEND_RETRY_MS } from "./console_suspend.js";
import { type GitHubIdentity, type LoginEnv, verifyGitHub } from "./github_login.js";
import type { LogStorage } from "./log.js";
import { type Result, refuse } from "./protocol.js";
import { type Credential, DAY_MS } from "./token_rules.js";
import type { TokenTable } from "./token_table.js";

/** A console session with no request for this time ends (the idle limit). */
export const CONSOLE_IDLE_DAYS = 30;
export const CONSOLE_IDLE_MS = CONSOLE_IDLE_DAYS * DAY_MS;
/** The broker checks the GitHub permission of a session in use again after this time. */
export const CONSOLE_CHECK_MS = 15 * 60_000;
/** A session with no successful permission check for this time is suspended: a long outage fails closed (#303). */
export const CONSOLE_UNCHECKED_MS = 24 * 60 * 60_000;
/** The margin of `checkDue` after the 15 minutes (see there). */
const ADMIT_MARGIN_MS = 60_000;
/** The last-use time and the idle limit move at most once in this time, to limit storage writes. */
const USE_STEP_MS = 60_000;
/** The actor of a suspension that the permission check makes. The check never revokes a session (#303). */
export { CHECK_ACTOR };

/** The GitHub check of `verifyGitHub` (github_login.ts). Tests give a fake. */
export type Verify = (githubToken: string, channel: string) => Promise<Result<GitHubIdentity>>;

/** The real GitHub check with the OAuth app of the Worker. No app means no answer: the session stays. */
export function githubVerifier(env: LoginEnv): Verify {
  return (githubToken, channel) => {
    const { COOR_GITHUB_CLIENT_ID: id, COOR_GITHUB_CLIENT_SECRET: secret } = env;
    // With no OAuth app the broker cannot check, so the session is suspended until the app is back (#303).
    if (!id || !secret) return Promise.resolve(refuse(403, "login_disabled", "GitHub login is not enabled"));
    return verifyGitHub(id, secret, githubToken, channel);
  };
}

/** The console fields of one token in the token list. They hold no secret. */
export interface SessionInfo {
  login: string;
  github_id: number;
  created_at: string;
  last_used_at?: string;
  /** The last successful GitHub permission check. */
  checked_at?: string;
  /** Absent for a session from before #154: it keeps its fixed 15-minute life. */
  idle_limit_days?: number;
  /** Present while the session is suspended (#303): the reason and the start time. */
  suspended?: { reason: string; since: string };
}

type Row = Record<string, unknown>;
const iso = (value: unknown): string | undefined =>
  typeof value === "number" && Number.isSafeInteger(value) ? new Date(value).toISOString() : undefined;

export class ConsoleSessions {
  /** The permission check in progress of each session, so that a parallel request waits for it (#121). */
  private readonly pending = new Map<string, Promise<unknown>>();
  /** The time of the last renewal that `renewNow` made for each session: a loop of requests makes no more GitHub calls. */
  private readonly renewedAt = new Map<string, number>();
  /** The suspended sessions (#303). */
  private readonly holds: ConsoleSuspensions;

  constructor(
    private readonly storage: LogStorage,
    private readonly tokens: TokenTable,
    private readonly audit: AuditLog,
    private readonly verify: Verify,
    private readonly renew: Renew = () => Promise.resolve({ kind: "config" }),
  ) {
    // The same statement as in login_desk.ts: either class can make the table first.
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS console_sessions (token_id TEXT PRIMARY KEY, account INTEGER NOT NULL, login TEXT NOT NULL)",
    );
    // A new table, not a change of console_sessions: a session from before #154 has no row here and keeps its old life.
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS console_session_state (token_id TEXT PRIMARY KEY, channel TEXT NOT NULL, sealed TEXT NOT NULL, last_used_ms INTEGER NOT NULL, checked_ms INTEGER NOT NULL, verified_ms INTEGER NOT NULL, ended TEXT)",
    );
    // The sessions that only the allow-list admits (#121): their last good check reported push, not admin or maintain.
    storage.sql.exec("CREATE TABLE IF NOT EXISTS console_list_sessions (token_id TEXT PRIMARY KEY)");
    ensureConsoleAllow(storage.sql);
    this.holds = new ConsoleSuspensions(storage, audit);
  }

  /**
   * Each session of this GitHub login checks its permission at its next
   * request (#121: a removed login). The check time 0 marks this forced
   * check: if GitHub cannot answer it, the session is suspended (fail closed).
   */
  checkSoon(login: string): void {
    this.storage.sql.exec(
      "UPDATE console_session_state SET checked_ms = 0 WHERE token_id IN (SELECT token_id FROM console_sessions WHERE lower(login) = lower(?))",
      login,
    );
  }

  /**
   * Record a new session. Runs in the issue transaction of login_desk.ts.
   * `listOnly` is true when only the allow-list admits it (GitHub permission push).
   */
  start(tokenId: string, channel: string, sealed: string, now: number, listOnly: boolean): void {
    const sql = this.storage.sql;
    sql.exec("DELETE FROM console_session_state WHERE token_id NOT IN (SELECT id FROM tokens)");
    sql.exec("DELETE FROM console_list_sessions WHERE token_id NOT IN (SELECT id FROM tokens)");
    this.holds.prune();
    if (listOnly) sql.exec("INSERT OR IGNORE INTO console_list_sessions VALUES (?)", tokenId);
    sql.exec(
      "INSERT INTO console_session_state VALUES (?, ?, ?, ?, ?, ?, NULL)",
      tokenId,
      channel,
      sealed,
      now,
      now,
      now,
    );
  }

  /** A request of an admitted console session: move its last use and its idle limit. */
  used(tokenId: string, now: number): void {
    const sql = this.storage.sql;
    sql.exec(
      "UPDATE console_session_state SET last_used_ms = ? WHERE token_id = ? AND last_used_ms <= ?",
      now,
      tokenId,
      now - USE_STEP_MS,
    );
    sql.exec(
      "UPDATE tokens SET expires_ms = ? WHERE id = ? AND revoked_ms IS NULL AND expires_ms > ? AND expires_ms <= ? AND id IN (SELECT token_id FROM console_session_state)",
      now + CONSOLE_IDLE_MS,
      tokenId,
      now,
      now + CONSOLE_IDLE_MS - USE_STEP_MS,
    );
  }

  /**
   * Check the GitHub permission of the calling session again when the last
   * check is 15 minutes old, or at once after a `deny` (#121). Only a live
   * session with a correct token hash starts a check. A loss of permission
   * suspends the session before the request is admitted (#303): the check
   * never revokes. A request of the same session that comes while a check
   * runs waits for that check, so it is not admitted before the check ends.
   * If GitHub cannot answer, an admin or maintain session stays (next check
   * 15 minutes later, suspended after 24 hours with no good check); a session
   * that only the allow-list admits, or a forced check after `deny`, is
   * suspended at once (fail closed). A suspended session checks again at its
   * next request, at most once each minute, and a good check resumes it. It
   * never throws.
   */
  async recheck(credential: Credential | null, now: number): Promise<void> {
    if (credential?.kind !== "token" || credential.seal === undefined || !SEAL_KEY_RE.test(credential.seal)) return;
    // The token check comes before the map: a wrong hash cannot start the check that a correct request then shares.
    if (!this.tokens.check(credential.id, credential.hash, now).ok) return;
    const running = this.pending.get(credential.id);
    if (running !== undefined) {
      await running;
      return;
    }
    // No await before the set in `run`: a parallel request finds the check in the map.
    await this.run(credential.id, this.check(credential.id, credential.hash, credential.seal, now, false));
  }

  /**
   * Renew the GitHub sign-in now and check the session (#381): the
   * `console/renew` route. It runs after a check that is in progress, never
   * beside it, so each renewal reads the pair that the last one saved.
   * Undefined means that there was nothing to check or the check failed.
   */
  async renewNow(credential: Credential, now: number): Promise<Outcome | undefined> {
    if (credential.kind !== "token" || credential.seal === undefined || !SEAL_KEY_RE.test(credential.seal)) return;
    if (!this.tokens.check(credential.id, credential.hash, now).ok) return;
    while (this.pending.has(credential.id)) await this.pending.get(credential.id);
    // A pair of a few minutes is good: no GitHub call, no audit entry. A suspended session resumes by renewing, so it is not throttled.
    if (renewThrottled(this.renewedAt.get(credential.id), now) && this.holds.hold(credential.id) === undefined)
      return "renewed";
    const outcome = await this.run(
      credential.id,
      this.check(credential.id, credential.hash, credential.seal, now, true),
    );
    if (outcome === "renewed") this.renewedAt.set(credential.id, now);
    else this.renewedAt.delete(credential.id);
    return outcome;
  }

  private async run<T>(id: string, check: Promise<T>): Promise<T> {
    this.pending.set(id, check);
    try {
      return await check;
    } finally {
      this.pending.delete(id);
    }
  }

  /** The check never throws. `asked` skips the 15-minute wait and renews at any expiry time. */
  private async check(
    id: string,
    hash: string,
    key: string,
    now: number,
    asked: boolean,
  ): Promise<Outcome | undefined> {
    let channel = "";
    let failClosed = false;
    try {
      const row = this.storage.sql
        .exec(
          "SELECT s.channel, s.sealed, s.checked_ms, s.verified_ms, c.account, l.token_id AS list_only FROM console_session_state s JOIN console_sessions c ON c.token_id = s.token_id LEFT JOIN console_list_sessions l ON l.token_id = s.token_id WHERE s.token_id = ?",
          id,
        )
        .toArray()[0];
      if (row === undefined) return "none";
      // A suspended session checks again sooner, so that it resumes soon after GitHub confirms the access.
      const interval = this.holds.hold(id) === undefined ? CONSOLE_CHECK_MS : SUSPEND_RETRY_MS;
      if (!asked && Number(row["checked_ms"]) > now - interval) return;
      // The check time 0 marks a forced check after `deny`. It stays 0 until an answer, so a lost check is tried again.
      const forced = Number(row["checked_ms"]) === 0;
      const listOnly = row["list_only"] !== null;
      if (!this.tokens.check(id, hash, now).ok) return;
      channel = String(row["channel"]);
      failClosed = forced || listOnly;
      if (!forced) this.storage.sql.exec("UPDATE console_session_state SET checked_ms = ? WHERE token_id = ?", now, id);
      const sealed = row["sealed"];
      const text = isSeal(sealed) ? await unseal(sealed, key, id) : null;
      const grant = text === null ? null : parseGrant(text);
      if (!isSeal(sealed) || grant === null) {
        this.suspend(id, channel, "the broker cannot read the GitHub sign-in", HINT.signIn, now);
        return "unreadable";
      }
      const first = await this.verify(grant.access, channel);
      // A revoke can come while GitHub answers: no suspend or resume entry follows it.
      if (!this.tokens.check(id, hash, now).ok) return;
      const parts = { storage: this.storage, audit: this.audit, renew: this.renew, verify: this.verify };
      const renewal = await renewIfDue(parts, { id, channel, key, sealed, grant, now }, first, asked, () =>
        this.tokens.check(id, hash, now),
      );
      if (renewal === "dropped") return;
      const { outcome, answer } = renewal;
      if (!answer.ok) {
        if (answer.refusal.code === "github_unavailable") {
          // No answer does not replace the reason of a suspension: the session stays suspended for its first
          // reason, and the audit history gets no entry for each flap of GitHub. The next try is in one minute.
          if (this.holds.hold(id) !== undefined) {
            this.storage.sql.exec("UPDATE console_session_state SET checked_ms = ? WHERE token_id = ?", now, id);
            console.warn(
              `coor: console permission check of suspended token ${id} failed: GitHub did not answer; next try in 1 minute`,
            );
            return outcome;
          }
          const why = forced
            ? "the login left the console allow-list and GitHub did not answer"
            : listOnly
              ? "the console allow-list admits the login and GitHub did not answer the write check"
              : Number(row["verified_ms"]) <= now - CONSOLE_UNCHECKED_MS
                ? "no good permission check for 24 h"
                : undefined;
          if (why !== undefined) this.suspend(id, channel, why, HINT.wait, now);
          else
            console.warn(
              `coor: console permission check of token ${id} failed: GitHub did not answer; next try in 15 minutes`,
            );
          return outcome;
        }
        const code = answer.refusal.code;
        const dead = code === "github_token";
        // A renewal that failed says why the access token that GitHub refused has no successor (#381).
        const operator = code === "login_disabled" || (dead && outcome === "config");
        const reason = !dead
          ? code === "login_disabled"
            ? "GitHub sign-in is not enabled on the broker"
            : "GitHub reports no access to the repository"
          : outcome === "refused" || outcome === "config"
            ? REASON[outcome]
            : "GitHub no longer accepts the sign-in";
        this.suspend(id, channel, reason, operator ? HINT.operator : dead ? HINT.signIn : HINT.access, now);
        return outcome;
      }
      const { id: account, login, permission } = answer.value;
      if (account !== Number(row["account"])) {
        this.suspend(id, channel, "GitHub reports a different account", HINT.signIn, now);
        return "unreadable";
      }
      if (!consolePermits(this.storage.sql, permission, login, account)) {
        this.suspend(id, channel, consoleRefusalText(permission), HINT.access, now);
        return outcome;
      }
      const sql = this.storage.sql;
      sql.exec("UPDATE console_sessions SET login = ? WHERE token_id = ?", login, id);
      sql.exec("UPDATE console_session_state SET checked_ms = ?, verified_ms = ? WHERE token_id = ?", now, now, id);
      if (permission === "push") sql.exec("INSERT OR IGNORE INTO console_list_sessions VALUES (?)", id);
      else sql.exec("DELETE FROM console_list_sessions WHERE token_id = ?", id);
      this.holds.resume(id, channel, now);
      return outcome;
    } catch (error) {
      console.error("coor: console permission check failed:", error instanceof Error ? error.name : "unknown error");
      // A forced check or a list-only session fails closed also on an exception.
      if (failClosed) this.suspendQuietly(id, hash, channel, "the console permission check failed", now);
    }
  }

  /**
   * True when the GitHub check of this session is due: a forced check after
   * `deny` (check time 0) or a last check 15 minutes old. The Gate refuses
   * such a session, so a route that does not run `recheck` first cannot serve
   * it (#121). False for a token that is not a session from #154 or later.
   * The 15-minute limit has a margin of one minute: `recheck` and the
   * admission of one request do not read the clock at the same time.
   */
  checkDue(id: string, now: number): boolean {
    const row = this.storage.sql
      .exec("SELECT checked_ms FROM console_session_state WHERE token_id = ?", id)
      .toArray()[0];
    if (row === undefined) return false;
    const checked = Number(row["checked_ms"]);
    return checked === 0 || checked <= now - CONSOLE_CHECK_MS - ADMIT_MARGIN_MS;
  }

  /** `suspend` for the error path: nothing for a token that ended meanwhile; it logs a failure and never throws. */
  private suspendQuietly(id: string, hash: string, channel: string, reason: string, now: number): void {
    try {
      if (this.tokens.check(id, hash, now).ok) this.suspend(id, channel, reason, HINT.wait, now);
    } catch (error) {
      console.error("coor: console session suspend failed:", error instanceof Error ? error.name : "unknown error");
    }
  }

  /**
   * Suspend one session for `reason` (#303). It never revokes: no route serves
   * the session until a good check resumes it or a revoke command ends it.
   * The time of this answer replaces a forced mark (check time 0): the
   * suspension now holds the session, and the next check waits one minute.
   */
  private suspend(id: string, channel: string, reason: string, hint: string, now: number): void {
    this.holds.suspend(id, channel, reason, hint, now);
    this.storage.sql.exec("UPDATE console_session_state SET checked_ms = ? WHERE token_id = ?", now, id);
  }

  /** The suspension of a session, or undefined. The Gate refuses each request of a suspended session. */
  held(id: string): Hold | undefined {
    return this.holds.hold(id);
  }

  /** Why a console session ended, for the refusal text, or undefined for a token that is not a console session. */
  endedReason(id: string, now: number, revokeReason: (id: string) => string | undefined): string | undefined {
    const row = this.storage.sql
      .exec(
        "SELECT t.revoked_ms, t.revoked_by, t.expires_ms, s.ended, s.token_id AS kept FROM tokens t JOIN console_sessions c ON c.token_id = t.id LEFT JOIN console_session_state s ON s.token_id = t.id WHERE t.id = ?",
        id,
      )
      .toArray()[0];
    if (row === undefined) return undefined;
    if (row["revoked_ms"] !== null) {
      if (typeof row["ended"] === "string") return row["ended"];
      const why = revokeReason(id);
      return `revoked by ${String(row["revoked_by"])}${why === undefined ? "" : `: ${why}`}`;
    }
    if (Number(row["expires_ms"]) > now) return undefined;
    return row["kept"] === null ? "the 15-minute session expired" : `no request for ${CONSOLE_IDLE_DAYS} days`;
  }

  /** The console fields of the token list, by token id. */
  infos(): Map<string, SessionInfo> {
    const rows = this.storage.sql
      .exec(
        "SELECT c.token_id, c.account, c.login, t.issued_ms, s.last_used_ms, s.verified_ms, s.token_id AS kept FROM console_sessions c JOIN tokens t ON t.id = c.token_id LEFT JOIN console_session_state s ON s.token_id = c.token_id",
      )
      .toArray();
    const out = new Map<string, SessionInfo>();
    const holds = this.holds.all();
    for (const row of rows as Row[]) {
      const info: SessionInfo = {
        login: String(row["login"]),
        github_id: Number(row["account"]),
        created_at: iso(row["issued_ms"]) ?? "",
      };
      if (row["kept"] !== null) {
        info.idle_limit_days = CONSOLE_IDLE_DAYS;
        const used = iso(row["last_used_ms"]);
        const checked = iso(row["verified_ms"]);
        if (used !== undefined) info.last_used_at = used;
        if (checked !== undefined) info.checked_at = checked;
      }
      const held = holds.get(String(row["token_id"]));
      if (held !== undefined) info.suspended = { reason: held.reason, since: iso(held.since_ms) ?? "" };
      out.set(String(row["token_id"]), info);
    }
    return out;
  }

  /** The token ids of each console session of a GitHub login. A GitHub login does not depend on case. */
  idsOfLogin(login: string): string[] {
    return this.storage.sql
      .exec("SELECT token_id FROM console_sessions WHERE lower(login) = lower(?)", login)
      .toArray()
      .map((row) => String(row["token_id"]));
  }
}
