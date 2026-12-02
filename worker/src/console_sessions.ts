// Console session life: last use, the 30-day idle limit and the GitHub permission check of NeoTech/agent-swarm#154 (Durable Objects SQLite storage, GitHub REST repository permissions).

import type { AuditLog } from "./audit.js";
import { SEAL_KEY_RE, isSeal, unseal } from "./console_seal.js";
import { consolePermits, consoleRefusalText, ensureConsoleAllow } from "./console_allow.js";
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
/** A session with no successful permission check for this time ends: a long outage fails closed. */
export const CONSOLE_UNCHECKED_MS = 24 * 60 * 60_000;
/** The last-use time and the idle limit move at most once in this time, to limit storage writes. */
const USE_STEP_MS = 60_000;
/** The actor of a revoke that the permission check makes. */
export const CHECK_ACTOR = "broker (GitHub permission check)";

/** The GitHub check of `verifyGitHub` (github_login.ts). Tests give a fake. */
export type Verify = (githubToken: string, channel: string) => Promise<Result<GitHubIdentity>>;

/** The real GitHub check with the OAuth app of the Worker. No app means no answer: the session stays. */
export function githubVerifier(env: LoginEnv): Verify {
  return (githubToken, channel) => {
    const { COOR_GITHUB_CLIENT_ID: id, COOR_GITHUB_CLIENT_SECRET: secret } = env;
    // With no OAuth app the broker cannot check, so the session ends, as a refresh failed before #154.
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
}

type Row = Record<string, unknown>;
const iso = (value: unknown): string | undefined =>
  typeof value === "number" && Number.isSafeInteger(value) ? new Date(value).toISOString() : undefined;

export class ConsoleSessions {
  constructor(
    private readonly storage: LogStorage,
    private readonly tokens: TokenTable,
    private readonly audit: AuditLog,
    private readonly verify: Verify,
  ) {
    // The same statement as in login_desk.ts: either class can make the table first.
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS console_sessions (token_id TEXT PRIMARY KEY, account INTEGER NOT NULL, login TEXT NOT NULL)",
    );
    // A new table, not a change of console_sessions: a session from before #154 has no row here and keeps its old life.
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS console_session_state (token_id TEXT PRIMARY KEY, channel TEXT NOT NULL, sealed TEXT NOT NULL, last_used_ms INTEGER NOT NULL, checked_ms INTEGER NOT NULL, verified_ms INTEGER NOT NULL, ended TEXT)",
    );
    ensureConsoleAllow(storage.sql);
  }

  /**
   * Each session of this GitHub login checks its permission at its next
   * request (#121: a removed login). The check time 0 marks this forced
   * check: if GitHub cannot answer it, the session ends (fail closed).
   */
  checkSoon(login: string): void {
    this.storage.sql.exec(
      "UPDATE console_session_state SET checked_ms = 0 WHERE token_id IN (SELECT token_id FROM console_sessions WHERE lower(login) = lower(?))",
      login,
    );
  }

  /** Record a new session. Runs in the issue transaction of login_desk.ts. */
  start(tokenId: string, channel: string, sealed: string, now: number): void {
    const sql = this.storage.sql;
    sql.exec("DELETE FROM console_session_state WHERE token_id NOT IN (SELECT id FROM tokens)");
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
   * check is 15 minutes old. Only a live session with a correct token hash
   * starts a check. A loss of permission revokes the session before the
   * request is admitted. If GitHub cannot answer, the session stays and the
   * next check is 15 minutes later. It never throws.
   */
  async recheck(credential: Credential | null, now: number): Promise<void> {
    if (credential?.kind !== "token" || credential.seal === undefined || !SEAL_KEY_RE.test(credential.seal)) return;
    const id = credential.id;
    try {
      const row = this.storage.sql
        .exec(
          "SELECT s.channel, s.sealed, s.checked_ms, s.verified_ms, c.account FROM console_session_state s JOIN console_sessions c ON c.token_id = s.token_id WHERE s.token_id = ?",
          id,
        )
        .toArray()[0];
      if (row === undefined || Number(row["checked_ms"]) > now - CONSOLE_CHECK_MS) return;
      const forced = Number(row["checked_ms"]) === 0;
      if (!this.tokens.check(id, credential.hash, now).ok) return;
      // The claim is in storage before the first await: a parallel request does not start a second check.
      this.storage.sql.exec("UPDATE console_session_state SET checked_ms = ? WHERE token_id = ?", now, id);
      const channel = String(row["channel"]);
      const sealed = row["sealed"];
      const github = isSeal(sealed) ? await unseal(sealed, credential.seal, id) : null;
      if (github === null) return this.end(id, channel, "the broker cannot read the GitHub sign-in", now);
      const answer = await this.verify(github, channel);
      if (!answer.ok) {
        if (answer.refusal.code === "github_unavailable") {
          if (forced)
            return this.end(id, channel, "the login left the console allow-list and GitHub did not answer", Date.now());
          if (Number(row["verified_ms"]) <= now - CONSOLE_UNCHECKED_MS)
            return this.end(id, channel, "no permission check for 24 h", Date.now());
          console.warn(
            `coor: console permission check of token ${id} failed: GitHub did not answer; next try in 15 minutes`,
          );
          return;
        }
        return this.end(
          id,
          channel,
          answer.refusal.code === "github_token"
            ? "GitHub no longer accepts the sign-in"
            : answer.refusal.code === "login_disabled"
              ? "GitHub sign-in is not enabled on the broker"
              : "GitHub reports no access to the repository",
          Date.now(),
        );
      }
      const { id: account, login, permission } = answer.value;
      if (account !== Number(row["account"]))
        return this.end(id, channel, "GitHub reports a different account", Date.now());
      if (!consolePermits(this.storage.sql, permission, login, account))
        return this.end(id, channel, consoleRefusalText(permission), Date.now());
      this.storage.sql.exec("UPDATE console_sessions SET login = ? WHERE token_id = ?", login, id);
      this.storage.sql.exec("UPDATE console_session_state SET verified_ms = ? WHERE token_id = ?", now, id);
    } catch (error) {
      console.error("coor: console permission check failed:", error instanceof Error ? error.name : "unknown error");
    }
  }

  /** Revoke one session for `reason`. The revoke, the reason and the audit entry commit together. */
  private end(id: string, channel: string, reason: string, now: number): void {
    const line = this.storage.transactionSync(() => {
      const revoked = this.tokens.revoke({ token_id: id }, CHECK_ACTOR, now);
      if (revoked === null || revoked.length === 0) return undefined;
      this.storage.sql.exec("UPDATE console_session_state SET ended = ? WHERE token_id = ?", reason, id);
      return this.audit.record(CHECK_ACTOR, "token_revoke", `token ${id} (console)`, reason, now, {
        channel,
        token_ids: [id],
      });
    });
    if (line !== undefined) console.log(line);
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
