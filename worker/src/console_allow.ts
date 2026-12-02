// Per-channel console allow-list of NeoTech/agent-swarm#121: a broker admin extends the console role rule to named write collaborators (Durable Objects SQLite storage, GitHub REST repository permissions).

import type { AuditLog } from "./audit.js";
import { githubLogin, record } from "./github_login.js";
import type { LogStorage } from "./log.js";
import { errorResponse } from "./protocol.js";
import type { Caller } from "./token_rules.js";

/** The most logins on the allow-list of one channel. */
export const MAX_CONSOLE_ALLOW = 256;

/**
 * A GitHub login does not depend on case, so the key does not either.
 * `account` is the GitHub account id that first used the entry; null until then.
 */
const TABLE =
  "CREATE TABLE IF NOT EXISTS console_allow (login TEXT PRIMARY KEY COLLATE NOCASE, added_ms INTEGER NOT NULL, added_by TEXT NOT NULL, account INTEGER)";

type Sql = LogStorage["sql"];

/** Make the allow-list table. Each class that reads it calls this first. */
export function ensureConsoleAllow(sql: Sql): void {
  sql.exec(TABLE);
}

/**
 * True if a GitHub permission admits a console session. `admin` and
 * `maintain` always do. `push` does only for a login on the allow-list of
 * the channel, and only for the GitHub account that first used the entry:
 * the first admitted use binds the account id, so a later owner of a freed
 * login is not admitted. `pull` and no access never do. Any error is a
 * refusal.
 */
export function consolePermits(sql: Sql, permission: unknown, login: unknown, account: unknown): boolean {
  if (permission === "admin" || permission === "maintain") return true;
  if (permission !== "push" || !githubLogin(login)) return false;
  if (typeof account !== "number" || !Number.isSafeInteger(account) || account <= 0) return false;
  try {
    const found =
      sql
        .exec("SELECT 1 FROM console_allow WHERE login = ? AND (account IS NULL OR account = ?)", login, account)
        .toArray().length > 0;
    if (found) sql.exec("UPDATE console_allow SET account = ? WHERE login = ? AND account IS NULL", account, login);
    return found;
  } catch {
    console.error("coor: console allow-list read failed; access refused");
    return false;
  }
}

/** The text of a console refusal for a GitHub permission. */
export function consoleRefusalText(permission: unknown): string {
  return permission === "push"
    ? "GitHub permission is push and the login is not on the console allow-list"
    : `GitHub permission is now ${String(permission)}, not admin or maintain`;
}

export interface AllowEntry {
  login: string;
  added_at: string;
  added_by: string;
  /** The GitHub account id that the first use bound, or null. */
  github_id: number | null;
}

/** What the channel object does after an allow-list request. */
export interface AllowResult {
  response: Response;
  auditLine?: string;
}

export class ConsoleAllowList {
  constructor(
    private readonly storage: LogStorage,
    private readonly audit: AuditLog,
    /** Make each console session of this login check its GitHub permission at its next request. */
    private readonly checkSoon: (login: string) => void,
  ) {
    ensureConsoleAllow(storage.sql);
  }

  list(): AllowEntry[] {
    return this.storage.sql
      .exec("SELECT login, added_ms, added_by, account FROM console_allow ORDER BY login COLLATE NOCASE")
      .toArray()
      .map((row) => ({
        login: String(row["login"]),
        added_at: new Date(Number(row["added_ms"])).toISOString(),
        added_by: String(row["added_by"]),
        github_id: typeof row["account"] === "number" ? row["account"] : null,
      }));
  }

  /**
   * GET lists the logins. POST `{"login": "<login>", "allow": true|false}`
   * adds or removes one login. Only the admin secret or an `admin` token can
   * change the list: a `channel-admin` cannot give console access.
   */
  serve(method: string, value: unknown, caller: Caller, now: number): AllowResult {
    if (method === "GET")
      return { response: Response.json({ logins: this.list() }, { headers: { "Cache-Control": "no-store" } }) };
    if (method !== "POST")
      return { response: errorResponse(405, "method_not_allowed", "this route takes GET and POST") };
    if (caller.role !== "admin")
      return { response: errorResponse(403, "forbidden", "only a broker admin can change the console allow-list") };
    const input = record(value);
    const { login, allow } = input;
    if (input !== value || Object.keys(input).length !== 2 || !githubLogin(login) || typeof allow !== "boolean")
      return {
        response: errorResponse(400, "bad_request", 'send {"login": "<github-login>", "allow": true or false}'),
      };
    return this.storage.transactionSync(() => {
      const sql = this.storage.sql;
      const present = sql.exec("SELECT login FROM console_allow WHERE login = ?", login).toArray().length > 0;
      if (allow === present) return { response: Response.json({ login, allowed: allow, changed: false }) };
      if (allow) {
        const count = Number(sql.exec("SELECT COUNT(*) AS n FROM console_allow").toArray()[0]?.["n"] ?? 0);
        if (count >= MAX_CONSOLE_ALLOW)
          return {
            response: errorResponse(
              409,
              "allow_limit",
              `the console allow-list has at most ${MAX_CONSOLE_ALLOW} logins`,
            ),
          };
        sql.exec("INSERT INTO console_allow VALUES (?, ?, ?, NULL)", login, now, caller.actor);
      } else {
        sql.exec("DELETE FROM console_allow WHERE login = ?", login);
        this.checkSoon(login);
      }
      const auditLine = this.audit.record(
        caller.actor,
        allow ? "console_allow" : "console_deny",
        `console access for github:${login}`,
        null,
        now,
      );
      return { response: Response.json({ login, allowed: allow, changed: true }), auditLine };
    });
  }
}
