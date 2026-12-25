// Access requests of outside GitHub accounts of NeoTech/agent-swarm#336: an admin approves a read-only account (Durable Objects SQLite storage, GitHub REST repository permissions).

import type { AuditLog } from "./audit.js";
import { parseChannelName } from "./channel.js";
import { githubLogin, record } from "./github_login.js";
import type { LogStorage } from "./log.js";
import { errorResponse } from "./protocol.js";
import type { Caller } from "./token_rules.js";

const DAY_MS = 86_400_000;
/** The most pending requests of one channel. A full table refuses new requests, not old decisions. */
export const MAX_PENDING_REQUESTS = 64;
/** The most agents that one approval can give. */
export const MAX_APPROVED_AGENTS = 16;
/** The longest life of one approval, in days. */
export const MAX_APPROVAL_DAYS = 365;
export const DEFAULT_APPROVAL_DAYS = 90;

/** The roles that an approval can give, from the least to the most. */
const ROLES = ["reader", "sender", "worker"] as const;
export type AccessRole = (typeof ROLES)[number];
const isAccessRole = (value: unknown): value is AccessRole => ROLES.includes(value as AccessRole);

/** The lower of two roles. */
export function lowerRole(a: AccessRole, b: AccessRole): AccessRole {
  return ROLES.indexOf(a) <= ROLES.indexOf(b) ? a : b;
}

/**
 * One row for each GitHub account id. The login is kept for the admin
 * commands and follows a rename at the next request or sign-in. `state` is
 * `pending`, `approved`, `denied` or `revoked`.
 */
const TABLE =
  "CREATE TABLE IF NOT EXISTS access_requests (account INTEGER PRIMARY KEY, login TEXT NOT NULL COLLATE NOCASE, state TEXT NOT NULL, role TEXT NOT NULL, agent TEXT, requested_ms INTEGER NOT NULL, decided_ms INTEGER, decided_by TEXT, agents INTEGER, expires_ms INTEGER)";

/** The accounts that lost their login to a different account, with that login. A separate table: an older broker reads the first one. */
const FORMER =
  "CREATE TABLE IF NOT EXISTS access_former (account INTEGER PRIMARY KEY, login TEXT NOT NULL COLLATE NOCASE)";

type Sql = LogStorage["sql"];
type Row = Record<string, unknown>;

export function ensureAccessRequests(sql: Sql): void {
  sql.exec(TABLE);
  sql.exec(FORMER);
}

/**
 * The name of a row by its account id. It has the form of a login, so each CLI can read and send it, and GitHub gives
 * no such login: a login has no two hyphens in a row.
 */
const idName = (account: number): string => `id--${account}`;
const ID_NAME = /^id--([1-9][0-9]{0,15})$/i;

/** The row that an admin names: `id--<account id>`, or the login. */
function findRow(sql: Sql, name: string): Row | undefined {
  const id = ID_NAME.exec(name)?.[1];
  const rows =
    id === undefined
      ? sql.exec("SELECT * FROM access_requests WHERE login = ?", name).toArray()
      : sql.exec("SELECT * FROM access_requests WHERE account = ?", Number(id)).toArray();
  return rows.length === 1 ? rows[0] : undefined;
}

/** A live approval of an outside account. */
export interface Grant {
  role: AccessRole;
  agents: number;
  expires_ms: number;
}

/** The answer of the login desk when it issues no token. */
export interface NoGrant {
  response: Response;
  auditLine?: string;
}

const live = (row: Row | undefined, now: number): boolean =>
  row?.["state"] === "approved" && Number(row["expires_ms"]) > now;

/**
 * The access of an account that GitHub gives read access only to a public
 * repository. A live approval gives a grant. A first sign-in records a
 * pending request and gives 202 with no token. A refresh never records a
 * request. Runs in the storage transaction of the login desk.
 */
export function outsideAccess(
  sql: Sql,
  audit: AuditLog,
  account: number,
  login: string,
  requested: unknown,
  agent: string,
  refresh: boolean,
  now: number,
): Grant | NoGrant {
  ensureAccessRequests(sql);
  const row = sql.exec("SELECT * FROM access_requests WHERE account = ?", account).toArray()[0];
  // A rename follows the login, but one login names one row: the row of the old owner gets the name of its
  // account id, and a live approval of a different account keeps the old login of this row.
  if (row !== undefined && row["login"] !== login && !holdsLogin(sql, login, account, now))
    sql.exec("UPDATE access_requests SET login = ? WHERE account = ?", login, account);
  if (live(row, now)) {
    const role = String(row?.["role"]);
    if (!isAccessRole(role)) return { response: errorResponse(500, "internal", "the access record is not valid") };
    return { role, agents: Number(row?.["agents"]), expires_ms: Number(row?.["expires_ms"]) };
  }
  const state = row?.["state"];
  if (state === "denied")
    return { response: errorResponse(403, "access_denied", "an admin denied the access request of this account") };
  if (state === "revoked")
    return { response: errorResponse(403, "access_revoked", "an admin revoked the access of this account") };
  if (state === "pending")
    return {
      response: errorResponse(409, "access_pending", "the access request of this account waits for an admin"),
    };
  if (refresh)
    return { response: errorResponse(403, "github_access", "the access of this account is not approved or expired") };
  if (holdsLogin(sql, login, account, now))
    return { response: errorResponse(409, "access_conflict", "a different account holds an approval for this login") };
  const pending = Number(
    sql.exec("SELECT COUNT(*) AS n FROM access_requests WHERE state = 'pending'").toArray()[0]?.["n"] ?? 0,
  );
  if (pending >= MAX_PENDING_REQUESTS)
    return { response: errorResponse(409, "access_limit", "the channel has too many pending access requests") };
  const role: AccessRole = isAccessRole(requested) ? requested : "worker";
  // An expired approval is replaced by a new request.
  sql.exec(
    "INSERT OR REPLACE INTO access_requests VALUES (?, ?, 'pending', ?, ?, ?, NULL, NULL, NULL, NULL)",
    account,
    login,
    role,
    agent,
    now,
  );
  const auditLine = audit.record(`github:${login}`, "access_request", `access for github:${login}`, role, now);
  return {
    response: Response.json(
      { access: "pending", login, role, agent },
      { status: 202, headers: { "Cache-Control": "no-store" } },
    ),
    auditLine,
  };
}

/**
 * True if a live approval of a different account holds `login`. Each other
 * row with this login is of an account that GitHub took the login from. The
 * row and its decision stay, with the name of the account id, so that the
 * admin commands find one row for each login.
 */
function holdsLogin(sql: Sql, login: string, account: number, now: number): boolean {
  const others = sql.exec("SELECT * FROM access_requests WHERE login = ? AND account != ?", login, account).toArray();
  if (others.some((other) => live(other, now))) return true;
  for (const other of others) {
    const id = Number(other["account"]);
    sql.exec("UPDATE access_requests SET login = ? WHERE account = ?", idName(id), id);
    sql.exec("INSERT OR REPLACE INTO access_former VALUES (?, ?)", id, login);
  }
  return false;
}

/** True if `agent` is a GitHub login agent of `account`: `gh-<id>` or `gh-<id>.<alias>`. */
function ofAccount(agent: string, account: number): boolean {
  const prefix = `gh-${account}`;
  return agent === prefix || agent.startsWith(`${prefix}.`);
}

/**
 * The live login tokens of an account that are not console sessions. The
 * role of the row decides, not the name: `gh-<id>.consolex` is an agent (#336).
 */
function liveTokens(sql: Sql, account: number, now: number): { id: string; agent: string }[] {
  return sql
    .exec(
      "SELECT id, agent FROM tokens WHERE revoked_ms IS NULL AND expires_ms > ? AND role != 'console' AND issued_by LIKE 'github:%'",
      now,
    )
    .toArray()
    .map((r) => ({ id: String(r["id"]), agent: String(r["agent"]) }))
    .filter((r) => ofAccount(r.agent, account));
}

/** The distinct live agents of an account other than `agent`. */
export function otherAgents(sql: Sql, account: number, agent: string, now: number): number {
  return new Set(
    liveTokens(sql, account, now)
      .map((r) => r.agent)
      .filter((name) => name !== agent),
  ).size;
}

export interface AccessEntry {
  login: string;
  github_id: number;
  state: string;
  role: string;
  agent: string | null;
  requested_at: string;
  decided_at: string | null;
  decided_by: string | null;
  agents: number | null;
  expires_at: string | null;
}

export interface AccessResult {
  response: Response;
  auditLine?: string;
  closeTokens: string[];
}

/** The approvals that the kill switch ended: the logins, the revoked tokens and the audit lines. */
export interface EndedAccess {
  logins: string[];
  tokens: string[];
  lines: string[];
}

const BAD =
  'send {"action": "approve", "login": "<github-login>", "role": "worker|sender|reader", "agents": 1-16, "days": 1-365} or {"action": "deny"|"revoke", "login": "<github-login>"}';

export class AccessRequests {
  constructor(
    private readonly storage: LogStorage,
    private readonly audit: AuditLog,
  ) {
    ensureAccessRequests(storage.sql);
  }

  list(): AccessEntry[] {
    const time = (value: unknown) => (typeof value === "number" ? new Date(value).toISOString() : null);
    return this.storage.sql
      .exec("SELECT * FROM access_requests ORDER BY state != 'pending', requested_ms")
      .toArray()
      .map((row) => ({
        login: String(row["login"]),
        github_id: Number(row["account"]),
        state: String(row["state"]),
        role: String(row["role"]),
        agent: typeof row["agent"] === "string" ? row["agent"] : null,
        requested_at: new Date(Number(row["requested_ms"])).toISOString(),
        decided_at: time(row["decided_ms"]),
        decided_by: typeof row["decided_by"] === "string" ? row["decided_by"] : null,
        agents: typeof row["agents"] === "number" ? row["agents"] : null,
        expires_at: time(row["expires_ms"]),
      }));
  }

  /** End one approval. Each live login token of the account ends with it. Returns the ids of these tokens. */
  private end(account: number, actor: string, now: number): string[] {
    const sql = this.storage.sql;
    sql.exec(
      "UPDATE access_requests SET state = 'revoked', decided_ms = ?, decided_by = ? WHERE account = ?",
      now,
      actor,
      account,
    );
    const ids = liveTokens(sql, account, now).map((r) => r.id);
    for (const id of ids) sql.exec("UPDATE tokens SET revoked_ms = ?, revoked_by = ? WHERE id = ?", now, actor, id);
    return ids;
  }

  /**
   * End each live approval with a decision time up to `through` (#642). A
   * pending request stays: it gives no access. Call it in the transaction of
   * the kill switch.
   */
  endAll(actor: string, why: string, channel: string, now: number, through: number): EndedAccess {
    const ended: EndedAccess = { logins: [], tokens: [], lines: [] };
    const rows = this.storage.sql
      .exec("SELECT * FROM access_requests WHERE state = 'approved' AND decided_ms <= ? ORDER BY account", through)
      .toArray();
    for (const row of rows.filter((r) => live(r, now))) {
      const login = String(row["login"]);
      const ids = this.end(Number(row["account"]), actor, now);
      ended.logins.push(login);
      ended.tokens.push(...ids);
      const target = `access for github:${login}`;
      ended.lines.push(this.audit.record(actor, "access_revoke", target, why, now, { channel, token_ids: ids }));
    }
    return ended;
  }

  /**
   * GET lists the requests. POST decides one. Only the admin secret or an
   * `admin` token can decide: a `channel-admin` can list.
   */
  serve(method: string, value: unknown, caller: Caller, now: number): AccessResult {
    const answer = (response: Response): AccessResult => ({ response, closeTokens: [] });
    if (method === "GET")
      return answer(Response.json({ requests: this.list() }, { headers: { "Cache-Control": "no-store" } }));
    if (method !== "POST") return answer(errorResponse(405, "method_not_allowed", "this route takes GET and POST"));
    if (caller.role !== "admin")
      return answer(errorResponse(403, "forbidden", "only a broker admin can decide an access request"));
    // The Worker sends `{"channel": "<key>", "input": {...}}`: the channel names the revoked tokens in the audit.
    const { channel, input: body } = record(value);
    const input = record(body);
    const { action, login, role, agents, days } = input;
    const approve = action === "approve";
    const keys = Object.keys(input).sort().join(",");
    if (
      typeof channel !== "string" ||
      !parseChannelName(channel).ok ||
      input !== body ||
      !githubLogin(login) ||
      (action !== "approve" && action !== "deny" && action !== "revoke") ||
      (approve
        ? keys !== "action,agents,days,login,role" ||
          !isAccessRole(role) ||
          !Number.isSafeInteger(agents) ||
          Number(agents) < 1 ||
          Number(agents) > MAX_APPROVED_AGENTS ||
          !Number.isSafeInteger(days) ||
          Number(days) < 1 ||
          Number(days) > MAX_APPROVAL_DAYS
        : keys !== "action,login")
    )
      return answer(errorResponse(400, "bad_request", BAD));
    return this.storage.transactionSync(() => {
      const sql = this.storage.sql;
      const row = findRow(sql, login);
      if (row === undefined) return answer(errorResponse(404, "not_found", "no access request of this login"));
      const account = Number(row["account"]);
      const state = String(row["state"]);
      const target = `access for github:${String(row["login"])}`;
      if (action === "approve") {
        if (state === "approved" && live(row, now))
          return answer(errorResponse(409, "access_state", "the access of this login is already approved"));
        // Two accounts asked with this login: the login does not say which one the admin means.
        const former = sql.exec("SELECT 1 FROM access_former WHERE login = ? AND account != ?", login, account);
        if (state === "pending" && !ID_NAME.test(login) && former.toArray().length > 0)
          return answer(
            errorResponse(
              409,
              "access_conflict",
              `more than one account had this login: list the requests and approve ${idName(account)} if the GitHub id is correct`,
            ),
          );
        const expires = now + Number(days) * DAY_MS;
        sql.exec(
          "UPDATE access_requests SET state = 'approved', role = ?, decided_ms = ?, decided_by = ?, agents = ?, expires_ms = ? WHERE account = ?",
          String(role),
          now,
          caller.actor,
          Number(agents),
          expires,
          account,
        );
        const why = `${String(role)}, ${String(agents)} agents, ${String(days)} days`;
        return {
          ...answer(
            Response.json({
              login: row["login"],
              state: "approved",
              role,
              agents,
              expires_at: new Date(expires).toISOString(),
            }),
          ),
          auditLine: this.audit.record(caller.actor, "access_approve", target, why, now),
        };
      }
      if (action === "deny") {
        if (state !== "pending")
          return answer(
            errorResponse(409, "access_state", `the access request of this login is ${state}, not pending`),
          );
        sql.exec(
          "UPDATE access_requests SET state = 'denied', decided_ms = ?, decided_by = ? WHERE account = ?",
          now,
          caller.actor,
          account,
        );
        return {
          ...answer(Response.json({ login: row["login"], state: "denied" })),
          auditLine: this.audit.record(caller.actor, "access_deny", target, null, now),
        };
      }
      if (state !== "approved")
        return answer(errorResponse(409, "access_state", `the access of this login is ${state}, not approved`));
      const ids = this.end(account, caller.actor, now);
      const auditLine = this.audit.record(caller.actor, "access_revoke", target, `${ids.length} tokens revoked`, now, {
        channel,
        token_ids: ids,
      });
      return {
        response: Response.json({ login: row["login"], state: "revoked", revoked_tokens: ids.length }),
        auditLine,
        closeTokens: ids,
      };
    });
  }
}
