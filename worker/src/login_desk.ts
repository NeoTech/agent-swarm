// Channel login policy, attempt limit and token issuance with Durable Object SQLite (Cloudflare storage docs).

import { type Profiles, profileLimit } from "./profiles.js";
import type { AuditLog } from "./audit.js";
import { CallerWindow } from "./caller_window.js";
import { parseChannelName } from "./channel.js";
import { githubLogin, record } from "./github_login.js";
import { errorResponse, refusalResponse } from "./protocol.js";
import { AUTH_HEADER } from "./forward.js";
import {
  HASH_RE,
  LOGIN_AGENT,
  TOKEN_ID_RE,
  decodeCredential,
  defaultLimits,
  isLoginAlias,
  isTokenAgent,
} from "./token_rules.js";
import type { TokenTable } from "./token_table.js";
import { CONSOLE_IDLE_DAYS, type ConsoleSessions } from "./console_sessions.js";
import { isSeal } from "./console_seal.js";
import { consolePermits, ensureConsoleAllow } from "./console_allow.js";
import { ensureNotes, patternRefusal } from "./channel_notes.js";
import { ensureLoginPolicy } from "./kill_switch.js";
import { type Grant, lowerRole, otherAgents, outsideAccess } from "./access_requests.js";

/** The reason of the revoke of a console session that a new sign-in of the same account replaces (#303). */
const REPLACED = "replaced by a new sign-in of the same account";

/** The logins of one GitHub account in one minute. The limit of one account does not change the others. */
export const LOGINS_PER_MINUTE = 20;
/** The header of a policy answer with the GitHub account of the live coor token that a login refreshes. */
export const ACCOUNT_HEADER = "x-coor-account";

export class LoginDesk {
  private readonly logins = new CallerWindow(LOGINS_PER_MINUTE, 60_000);

  constructor(
    private readonly sql: SqlStorage,
    private readonly tokens: TokenTable,
    private readonly audit: AuditLog,
    private readonly profiles?: Profiles,
    private readonly sessions?: ConsoleSessions,
  ) {
    ensureLoginPolicy(sql);
    sql.exec(
      "CREATE TABLE IF NOT EXISTS console_sessions (token_id TEXT PRIMARY KEY, account INTEGER NOT NULL, login TEXT NOT NULL)",
    );
    ensureConsoleAllow(sql);
    ensureNotes(sql);
  }

  config(): Response {
    const policy = this.sql.exec("SELECT enabled FROM login_policy WHERE id = 1").toArray()[0];
    return Response.json({ login: policy?.["enabled"] === 1 ? "on" : "off" });
  }

  configure(value: unknown): Response {
    const login = record(value)["login"];
    if (Object.keys(record(value)).length !== 1 || (login !== "on" && login !== "off"))
      return errorResponse(400, "bad_request", 'set "login" to "on" or "off"');
    this.sql.exec(
      "INSERT INTO login_policy VALUES (1, ?, 0, 0) ON CONFLICT(id) DO UPDATE SET enabled = excluded.enabled",
      login === "on" ? 1 : 0,
    );
    return Response.json({ login });
  }

  /** Answers a login route of the channel object, or gives `undefined` for a different route. */
  async serve(path: string, request: Request, storage: DurableObjectStorage): Promise<Response | undefined> {
    if (!["/login/status", "/login/admit", "/login/issue"].includes(path)) return undefined;
    const value: unknown =
      path === "/login/issue" ? await request.json() : decodeCredential(request.headers.get(AUTH_HEADER) ?? "");
    // The token row and its audit entry commit together. The log line follows the commit.
    const answer = storage.transactionSync(() => this.handle(path, value, Date.now()));
    if (answer.auditLine !== undefined) console.log(answer.auditLine);
    return answer.response;
  }

  /** Runs in the storage transaction of the caller. The caller logs `auditLine` after the commit. */
  handle(path: string, value: unknown, now: number): { response: Response; auditLine?: string } {
    const response = this.answer(path, value, now);
    return response instanceof Response ? { response } : response;
  }

  /** The GitHub account id of a live token of a login, or undefined. */
  private holder(credential: unknown, now: number): string | undefined {
    const { id, hash } = record(credential);
    if (typeof id !== "string" || !TOKEN_ID_RE.test(id) || typeof hash !== "string" || !HASH_RE.test(hash)) return;
    const token = this.tokens.check(id, hash, now);
    return token.ok && LOGIN_AGENT.test(token.value.agent) ? /^gh-(\d+)/.exec(token.value.agent)?.[1] : undefined;
  }

  private answer(path: string, value: unknown, now: number): Response | { response: Response; auditLine: string } {
    // The columns minute and attempts of an older version have no use now.
    const policy = this.sql.exec("SELECT enabled FROM login_policy WHERE id = 1").toArray()[0];
    if (policy?.["enabled"] !== 1) return errorResponse(403, "login_disabled", "GitHub login is off for this channel");
    // A Worker of an older version asks `admit` before the GitHub check.
    if (path === "/login/status" || path === "/login/admit") {
      const holder = this.holder(value, now);
      return new Response(null, { status: 204, headers: holder === undefined ? {} : { [ACCOUNT_HEADER]: holder } });
    }
    const {
      channel,
      account,
      agent: alias,
      role: requestedRole,
      login,
      permission,
      id,
      hash,
      refresh,
      sealed,
    } = record(value);
    const bad = () => errorResponse(500, "internal", "the broker could not complete the login");
    if (
      path !== "/login/issue" ||
      typeof channel !== "string" ||
      !parseChannelName(channel).ok ||
      typeof account !== "number" ||
      !Number.isSafeInteger(account) ||
      account <= 0 ||
      !githubLogin(login) ||
      !["public", "pull", "push", "maintain", "admin"].includes(String(permission)) ||
      (requestedRole !== undefined &&
        requestedRole !== "reader" &&
        requestedRole !== "sender" &&
        requestedRole !== "worker" &&
        requestedRole !== "console") ||
      (alias !== undefined && !isLoginAlias(alias)) ||
      typeof id !== "string" ||
      !TOKEN_ID_RE.test(id) ||
      typeof hash !== "string" ||
      !HASH_RE.test(hash) ||
      (sealed !== undefined && !isSeal(sealed))
    )
      return bad();
    const wait = this.logins.wait(String(account), now);
    if (wait > 0) {
      const message = `this GitHub account can log in ${LOGINS_PER_MINUTE} times in one minute`;
      const response = errorResponse(429, "rate_limited", message);
      response.headers.set("Retry-After", String(wait));
      return response;
    }
    this.logins.count(String(account), now);

    const prefix = `gh-${account}`;
    let agent = alias === undefined ? prefix : `${prefix}.${alias}`;
    let cap = requestedRole;
    let replaces: string | undefined;
    if (refresh !== undefined) {
      const { id: oldId, hash: oldHash } = record(refresh);
      if (
        typeof oldId !== "string" ||
        !TOKEN_ID_RE.test(oldId) ||
        typeof oldHash !== "string" ||
        !HASH_RE.test(oldHash)
      )
        return bad();
      const old = this.tokens.check(oldId, oldHash, now);
      if (!old.ok) return refusalResponse(old.refusal);
      const { agent: oldAgent, role: oldRole } = old.value;
      if (
        (oldAgent !== prefix && !oldAgent.startsWith(`${prefix}.`)) ||
        (oldRole !== "reader" && oldRole !== "sender" && oldRole !== "worker" && oldRole !== "console")
      )
        return errorResponse(403, "github_access", "this GitHub account cannot refresh this credential");
      agent = oldAgent;
      cap = oldRole;
      // A console refresh revokes the old session only after the new token is issued (#214).
      if (oldRole === "console") replaces = oldId;
    }
    const consolePrefix = `${prefix}.console`;
    if (cap === "console" && refresh === undefined) {
      if (typeof alias === "string" && alias.length > 32)
        return errorResponse(400, "bad_request", "console alias has at most 32 characters");
      agent = alias === undefined ? consolePrefix : `${consolePrefix}.${alias}`;
    }
    if (cap !== "console" && (agent === consolePrefix || agent.startsWith(`${consolePrefix}.`)))
      return errorResponse(400, "bad_request", "this agent name is reserved for console sessions");
    if (!isTokenAgent(agent) || !LOGIN_AGENT.test(agent)) return bad();
    // A console issue and a console refresh both check the permission that GitHub reports now (#121).
    if (cap === "console" && !consolePermits(this.sql, permission, login, account))
      return errorResponse(
        403,
        "github_access",
        "console requires admin or maintain permission, or push permission and a place on the console allow-list",
      );
    // An account with read access to a public repository only needs an approval of an admin (#336).
    let grant: Grant | undefined;
    if (permission === "public" && cap !== "console") {
      const access = outsideAccess(this.sql, this.audit, account, login, cap, agent, refresh !== undefined, now);
      if ("response" in access)
        return access.auditLine === undefined ? access.response : { ...access, auditLine: access.auditLine };
      grant = access;
    }
    const top = grant !== undefined ? grant.role : permission !== "pull" ? "worker" : "sender";
    const role = cap === "console" ? "console" : cap === "reader" || cap === "sender" ? lowerRole(cap, top) : top;

    if (
      role === "console" &&
      this.sql
        .exec(
          "SELECT 1 FROM tokens WHERE agent = ? AND role != 'console' AND revoked_ms IS NULL AND expires_ms > ? LIMIT 1",
          agent,
          now,
        )
        .toArray().length > 0
    )
      return errorResponse(409, "agent_conflict", "revoke the old agent credential or choose a console alias");
    // The agent id pattern of the channel notes (#338) checks each new agent id. A refresh keeps its old id,
    // and a console session is not an agent.
    if (role !== "console" && refresh === undefined) {
      const refusal = patternRefusal(this.sql, agent);
      if (refusal !== null) return refusal;
    }
    // Existing manually issued agent names can predate the reserved namespace. A revoked or
    // expired row no longer holds the name (#214).
    const actor = `github:${login}`;
    if (
      this.sql
        .exec(
          "SELECT 1 FROM tokens WHERE agent = ? AND issued_by NOT LIKE 'github:%' AND revoked_ms IS NULL AND expires_ms > ? LIMIT 1",
          agent,
          now,
        )
        .toArray().length
    )
      return errorResponse(409, "agent_conflict", "this agent name is already in use");
    if (role !== "console" && this.profiles && !this.profiles.available(agent, now)) return profileLimit();
    // A console session with a sealed GitHub grant has no fixed life: it ends on revoke, on a lost
    // permission, or after 30 days with no request (#154). Without a seal it keeps the old 15 minutes.
    const lasting = role === "console" && sealed !== undefined && this.sessions !== undefined;
    if (grant !== undefined && refresh === undefined && otherAgents(this.sql, account, agent, now) >= grant.agents)
      return errorResponse(409, "access_limit", "the approval of this account allows no more agents");
    // A token of an approved outside account ends at the latest with its approval.
    const ttl_days =
      role !== "console"
        ? Math.min(30, grant === undefined ? 30 : (grant.expires_ms - now) / 86_400_000)
        : lasting
          ? CONSOLE_IDLE_DAYS
          : 15 / 1440;
    const issued = this.tokens.issue(id, hash, { agent, role, limits: defaultLimits(role), ttl_days }, actor, now);
    if (!issued.ok) return refusalResponse(issued.refusal);
    // Rotation ends the previous console session in the issuance transaction, after the new token exists.
    // It is an explicit action of the same person: the new sign-in shows the old token and a new GitHub grant (#303).
    const replacedLine =
      replaces !== undefined && (this.tokens.revoke({ token_id: replaces }, actor, now)?.length ?? 0) > 0
        ? this.audit.record(actor, "token_revoke", `token ${replaces} (console)`, REPLACED, now, {
            channel,
            token_ids: [replaces],
          })
        : undefined;
    const profileLine =
      role !== "console" && this.profiles?.login(id, agent, account, login, now)
        ? this.audit.record(actor, "profile_set", agent, "owner", now)
        : undefined;
    if (role === "console") {
      // Keep the row of an ended session while its token row is kept, so that the console can say why it ended.
      this.sql.exec("DELETE FROM console_sessions WHERE token_id NOT IN (SELECT id FROM tokens)");
      this.sql.exec("INSERT INTO console_sessions VALUES (?, ?, ?)", id, account, login);
      if (lasting && typeof sealed === "string") this.sessions?.start(id, channel, sealed, now, permission === "push");
    }
    const auditLine = this.audit.record(
      actor,
      role === "console" ? "console_login" : "token_login",
      `token ${id} (${role}) for ${agent}`,
      String(permission),
      now,
      {
        channel,
        token_ids: [id],
      },
    );
    return {
      response: Response.json(issued.value, { status: 201 }),
      auditLine: [replacedLine, auditLine, profileLine].filter((line) => line !== undefined).join("\n"),
    };
  }
}
