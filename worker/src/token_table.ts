// Token table of one channel on SQLite: only the SHA-256 hash of a token is kept, with its agent, role, limits, expiry and revocation (docs/protocol.md, section 13); Cloudflare Durable Objects SQLite storage API docs, NeoTech/agent-swarm#6.

import { ACCOUNT_SHARE, SMALL_ACCOUNT, tableRoom } from "./account_share.js";
import type { SessionInfo } from "./console_sessions.js";
import type { LogStorage } from "./log.js";
import { type Refusal, type Result, refuse } from "./protocol.js";
import {
  DAY_MS,
  type IssueInput,
  type Limits,
  MAX_TOKENS_PER_AGENT,
  MAX_TOKENS_PER_CHANNEL,
  type RevokeInput,
  type Role,
  isRole,
} from "./token_rules.js";

/** A revoked or expired row stays this long for the list, then it is deleted. */
export const KEEP_ENDED_MS = 30 * DAY_MS;
/** The window of the message rate. */
export const RATE_WINDOW_MS = 60 * 1000;

export type TokenState = "live" | "revoked" | "expired";

/** One token as the list shows it. It has no hash and no secret. */
export interface TokenInfo {
  token_id: string;
  agent: string;
  role: Role;
  state: TokenState;
  issued_at: string;
  expires_at: string;
  revoked_at?: string;
  issued_by: string;
  revoked_by?: string;
  /** Why the token ended: `expired` or `revoked by <actor>`. The token list sets it. */
  ended?: string;
  /** The reason of the revoke, from the audit history of the channel. */
  revoke_reason?: string;
  limits: Limits;
  /** The GitHub login, last use and last permission check of a console session (#154). */
  console?: SessionInfo;
}

/** A token that passed the check. */
export interface LiveToken {
  id: string;
  agent: string;
  role: Role;
  expires: number;
  limits: Limits;
}

type Row = Record<string, unknown>;

function num(row: Row | undefined, key: string): number {
  const value = row?.[key];
  if (typeof value !== "number" || !Number.isSafeInteger(value))
    throw new Error(`token storage: column ${key} is not a whole number`);
  return value;
}

function text(row: Row, key: string): string {
  const value = row[key];
  if (typeof value !== "string") throw new Error(`token storage: column ${key} is not text`);
  return value;
}

function role(row: Row): Role {
  const value = row["role"];
  if (!isRole(value)) throw new Error("token storage: unknown role");
  return value;
}

function limits(row: Row): Limits {
  return {
    messages_per_minute: num(row, "rate"),
    body_bytes: num(row, "body_bytes"),
    streams: num(row, "streams"),
    leases: num(row, "leases"),
  };
}

/** Compare two hashes of the same length. The time does not depend on the place of the first difference. */
export function sameHash(a: string, b: string): boolean {
  if (a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return diff === 0;
}

const BAD_TOKEN: Refusal = { status: 401, code: "unauthorized", message: "bad token" };

export class TokenTable {
  constructor(private readonly storage: LogStorage) {
    const sql = storage.sql;
    sql.exec(
      "CREATE TABLE IF NOT EXISTS tokens (id TEXT PRIMARY KEY, hash TEXT NOT NULL, agent TEXT NOT NULL, role TEXT NOT NULL, issued_ms INTEGER NOT NULL, expires_ms INTEGER NOT NULL, revoked_ms INTEGER, issued_by TEXT NOT NULL, revoked_by TEXT, rate INTEGER NOT NULL, body_bytes INTEGER NOT NULL, streams INTEGER NOT NULL, leases INTEGER NOT NULL, win_start INTEGER NOT NULL DEFAULT 0, win_count INTEGER NOT NULL DEFAULT 0)",
    );
    sql.exec("CREATE INDEX IF NOT EXISTS tokens_agent ON tokens (agent)");
  }

  private info(row: Row, now: number): TokenInfo {
    const revoked = row["revoked_ms"];
    const expires = num(row, "expires_ms");
    const info: TokenInfo = {
      token_id: text(row, "id"),
      agent: text(row, "agent"),
      role: role(row),
      state: revoked !== null ? "revoked" : now >= expires ? "expired" : "live",
      issued_at: new Date(num(row, "issued_ms")).toISOString(),
      expires_at: new Date(expires).toISOString(),
      issued_by: text(row, "issued_by"),
      limits: limits(row),
    };
    if (revoked !== null) {
      info.revoked_at = new Date(num(row, "revoked_ms")).toISOString();
      info.revoked_by = text(row, "revoked_by");
    }
    return info;
  }

  /** Delete each row that was revoked or expired more than 30 days before `now`. */
  private purge(now: number): void {
    const cutoff = now - KEEP_ENDED_MS;
    this.storage.sql.exec(
      "DELETE FROM tokens WHERE expires_ms < ? OR (revoked_ms IS NOT NULL AND revoked_ms < ?)",
      cutoff,
      cutoff,
    );
  }

  /** The agent of each live token, one item for each token. */
  private liveAgents(now: number): string[] {
    return this.storage.sql
      .exec("SELECT agent FROM tokens WHERE revoked_ms IS NULL AND expires_ms > ?", now)
      .toArray()
      .map((row) => text(row, "agent"));
  }

  /**
   * Store a new token. `id` and `hash` come from the Worker: the table never
   * gets the token text. The checks and the insert are one transaction.
   */
  issue(id: string, hash: string, input: IssueInput, actor: string, now: number): Result<TokenInfo> {
    return this.storage.transactionSync(() => {
      const sql = this.storage.sql;
      this.purge(now);
      // A suspended console session is live (#303). Its holder or an admin can revoke it.
      const how = "a token can revoke itself, and an admin can revoke any token; a suspended console session counts";
      const live = this.liveAgents(now);
      if (live.filter((agent) => agent === input.agent).length >= MAX_TOKENS_PER_AGENT) {
        return refuse(
          409,
          "token_limit",
          `the agent has ${MAX_TOKENS_PER_AGENT} live tokens: revoke one first (${how})`,
        );
      }
      const room = tableRoom(live, input.agent, MAX_TOKENS_PER_CHANNEL);
      if (room !== "room") {
        const full = {
          account: `the GitHub account has ${ACCOUNT_SHARE} or more live tokens: revoke one first (${how})`,
          reserve: `the last places of the channel are for accounts with less than ${SMALL_ACCOUNT} live tokens: revoke one first (${how})`,
          channel: `the channel has ${MAX_TOKENS_PER_CHANNEL} live tokens: revoke one first`,
        };
        return refuse(409, "token_limit", full[room]);
      }
      // A second token with the id of a kept row is refused by the primary key. The caller makes a new id.
      if (sql.exec("SELECT id FROM tokens WHERE id = ?", id).toArray()[0] !== undefined) {
        return refuse(500, "internal", "the broker could not complete the request");
      }
      const expires = Math.round(now + input.ttl_days * DAY_MS);
      const l = input.limits;
      sql.exec(
        "INSERT INTO tokens (id, hash, agent, role, issued_ms, expires_ms, issued_by, rate, body_bytes, streams, leases) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        id,
        hash,
        input.agent,
        input.role,
        now,
        expires,
        actor,
        l.messages_per_minute,
        l.body_bytes,
        l.streams,
        l.leases,
      );
      const row = sql.exec("SELECT * FROM tokens WHERE id = ?", id).toArray()[0];
      if (row === undefined) throw new Error("token storage: the new row is not there");
      return { ok: true, value: this.info(row, now) };
    });
  }

  /**
   * Check a presented token. An unknown id and a wrong hash give the same
   * answer. Only the holder of the real token learns that it is revoked or
   * expired.
   */
  check(id: string, hash: string, now: number): Result<LiveToken> {
    const row = this.storage.sql.exec("SELECT * FROM tokens WHERE id = ?", id).toArray()[0];
    // The compare also runs for an unknown id, so that the time does not show which ids exist.
    const known = row === undefined ? "" : text(row, "hash");
    const same = sameHash(known.padEnd(hash.length, "0"), hash);
    if (row === undefined || !same) return { ok: false, refusal: BAD_TOKEN };
    if (row["revoked_ms"] !== null) return refuse(401, "unauthorized", "the token is revoked");
    const expires = num(row, "expires_ms");
    if (now >= expires) return refuse(401, "unauthorized", "the token is expired");
    return { ok: true, value: { id, agent: text(row, "agent"), role: role(row), expires, limits: limits(row) } };
  }

  /** True for a token that is revoked, or that the table no longer keeps. */
  isRevoked(id: string): boolean {
    const row = this.storage.sql.exec("SELECT revoked_ms FROM tokens WHERE id = ?", id).toArray()[0];
    return row === undefined || row["revoked_ms"] !== null;
  }

  /** The ids of each kept token of `agent`, live or ended. */
  idsOf(agent: string): string[] {
    return this.storage.sql
      .exec("SELECT id FROM tokens WHERE agent = ?", agent)
      .toArray()
      .map((row) => text(row, "id"));
  }

  /** Each kept token, the oldest first. */
  list(now: number): TokenInfo[] {
    this.purge(now);
    return this.storage.sql
      .exec("SELECT * FROM tokens ORDER BY issued_ms, id")
      .toArray()
      .map((row) => this.info(row, now));
  }

  /**
   * Revoke one token, each token of an agent, or each token of the channel.
   * Returns the ids that this call revoked, or null if the one token id is
   * not in the table. A revoked row never becomes live again.
   */
  revoke(target: RevokeInput, actor: string, now: number): string[] | null {
    return this.storage.transactionSync(() => {
      const sql = this.storage.sql;
      const open = "revoked_ms IS NULL";
      let rows: Row[];
      if ("token_id" in target) {
        if (sql.exec("SELECT id FROM tokens WHERE id = ?", target.token_id).toArray()[0] === undefined) return null;
        rows = sql.exec(`SELECT id FROM tokens WHERE id = ? AND ${open}`, target.token_id).toArray();
      } else if ("agent" in target) {
        rows = sql.exec(`SELECT id FROM tokens WHERE agent = ? AND ${open}`, target.agent).toArray();
      } else if ("all" in target) {
        rows = sql.exec(`SELECT id FROM tokens WHERE ${open}`).toArray();
      } else if ("console_login" in target) {
        // The gate resolves a console login target (#154) to token ids. It never means "all".
        rows = [];
      } else {
        // A new target form must get its own branch: the compiler refuses this line until it has one.
        const unknown: never = target;
        throw new Error(`token storage: unknown revoke target ${JSON.stringify(unknown)}`);
      }
      const ids = rows.map((row) => text(row, "id"));
      for (const id of ids) {
        sql.exec("UPDATE tokens SET revoked_ms = ?, revoked_by = ? WHERE id = ?", now, actor, id);
      }
      return ids;
    });
  }

  /** The seconds until the token can send again, or 0 if it can send now. */
  sendWait(id: string, limit: number, now: number): number {
    const row = this.storage.sql.exec("SELECT win_start, win_count FROM tokens WHERE id = ?", id).toArray()[0];
    if (row === undefined) return 0;
    const start = num(row, "win_start");
    // A broker clock that went back starts a new window.
    if (now < start || now - start >= RATE_WINDOW_MS) return limit > 0 ? 0 : RATE_WINDOW_MS / 1000;
    if (num(row, "win_count") < limit) return 0;
    return Math.max(1, Math.ceil((start + RATE_WINDOW_MS - now) / 1000));
  }

  /** Count one stored message of the token. */
  countSend(id: string, now: number): void {
    const sql = this.storage.sql;
    const row = sql.exec("SELECT win_start FROM tokens WHERE id = ?", id).toArray()[0];
    if (row === undefined) return;
    const start = num(row, "win_start");
    if (now < start || now - start >= RATE_WINDOW_MS) {
      sql.exec("UPDATE tokens SET win_start = ?, win_count = 1 WHERE id = ?", now, id);
    } else {
      sql.exec("UPDATE tokens SET win_count = win_count + 1 WHERE id = ?", id);
    }
  }
}
