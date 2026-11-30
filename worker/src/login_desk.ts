// Channel login policy, attempt limit and token issuance with Durable Object SQLite (Cloudflare storage docs).

import type { AuditLog } from "./audit.js";
import { parseChannelName } from "./channel.js";
import { githubLogin, record } from "./github_login.js";
import { errorResponse, refusalResponse } from "./protocol.js";
import { HASH_RE, LOGIN_AGENT, TOKEN_ID_RE, defaultLimits, isLoginAlias, isTokenAgent } from "./token_rules.js";
import type { TokenTable } from "./token_table.js";

export class LoginDesk {
  constructor(
    private readonly sql: SqlStorage,
    private readonly tokens: TokenTable,
    private readonly audit: AuditLog,
  ) {
    sql.exec(
      "CREATE TABLE IF NOT EXISTS login_policy (id INTEGER PRIMARY KEY, enabled INTEGER NOT NULL, minute INTEGER NOT NULL, attempts INTEGER NOT NULL)",
    );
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
    const value: unknown = path === "/login/issue" ? await request.json() : null;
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

  private answer(path: string, value: unknown, now: number): Response | { response: Response; auditLine: string } {
    const policy = this.sql.exec("SELECT enabled, minute, attempts FROM login_policy WHERE id = 1").toArray()[0];
    if (policy?.["enabled"] !== 1) return errorResponse(403, "login_disabled", "GitHub login is off for this channel");
    if (path === "/login/status") return new Response(null, { status: 204 });
    if (path === "/login/admit") {
      const minute = Math.floor(now / 60_000);
      const attempts = policy["minute"] === minute ? Number(policy["attempts"]) : 0;
      if (attempts >= 20) {
        const response = errorResponse(429, "rate_limited", "this channel can check 20 GitHub logins per minute");
        response.headers.set("Retry-After", String(60 - Math.floor((now % 60_000) / 1000)));
        return response;
      }
      this.sql.exec("UPDATE login_policy SET minute = ?, attempts = ? WHERE id = 1", minute, attempts + 1);
      return new Response(null, { status: 204 });
    }
    const { channel, account, agent: alias, role: requestedRole, login, permission, id, hash, refresh } = record(value);
    const bad = () => errorResponse(500, "internal", "the broker could not complete the login");
    if (
      path !== "/login/issue" ||
      typeof channel !== "string" ||
      !parseChannelName(channel).ok ||
      typeof account !== "number" ||
      !Number.isSafeInteger(account) ||
      account <= 0 ||
      !githubLogin(login) ||
      (permission !== "pull" && permission !== "push") ||
      (requestedRole !== undefined &&
        requestedRole !== "reader" &&
        requestedRole !== "sender" &&
        requestedRole !== "worker") ||
      (alias !== undefined && !isLoginAlias(alias)) ||
      typeof id !== "string" ||
      !TOKEN_ID_RE.test(id) ||
      typeof hash !== "string" ||
      !HASH_RE.test(hash)
    )
      return bad();

    const prefix = `gh-${account}`;
    let agent = alias === undefined ? prefix : `${prefix}.${alias}`;
    let cap = requestedRole;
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
        (oldRole !== "reader" && oldRole !== "sender" && oldRole !== "worker")
      )
        return errorResponse(403, "github_access", "this GitHub account cannot refresh this credential");
      agent = oldAgent;
      cap = oldRole;
    }
    if (!isTokenAgent(agent) || !LOGIN_AGENT.test(agent)) return bad();
    const role = cap === "reader" || cap === "sender" ? cap : permission === "push" ? "worker" : "sender";

    // Existing manually issued agent names can predate the reserved namespace.
    const actor = `github:${login}`;
    if (
      this.sql.exec("SELECT 1 FROM tokens WHERE agent = ? AND issued_by NOT LIKE 'github:%' LIMIT 1", agent).toArray()
        .length
    )
      return errorResponse(409, "agent_conflict", "this agent name is already in use");
    const issued = this.tokens.issue(id, hash, { agent, role, limits: defaultLimits(role), ttl_days: 30 }, actor, now);
    if (!issued.ok) return refusalResponse(issued.refusal);
    const auditLine = this.audit.record(actor, "token_login", `token ${id} (${role}) for ${agent}`, permission, now, {
      channel,
      token_ids: [id],
    });
    return { response: Response.json(issued.value, { status: 201 }), auditLine };
  }
}
