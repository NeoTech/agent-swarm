// Agent metadata in Cloudflare Durable Objects SQLite; verified GitHub login identity per GitHub REST API and issue #119.
import { tableRoom } from "./account_share.js";
import { Aliases } from "./aliases.js";
import { AuditLog } from "./audit.js";
import type { LogStorage } from "./log.js";
import { errorResponse } from "./protocol.js";
import { profileInput } from "./profile_rules.js";
import { type Caller, isTokenAgent } from "./token_rules.js";

/** The most profiles of one channel. */
const MAX_PROFILES = 512;
/** The most events in the detail of one agent. */
export const PROFILE_EVENTS = 10;
/** The actor of the audit entry of a profile that the broker removes at a limit. */
export const CLEANUP_ACTOR = "broker (profile limit)";

export const profileLimit = (): Response =>
  errorResponse(
    409,
    "profile_limit",
    "the channel or the GitHub account has too many profiles: an admin can remove one (coor admin profile remove)",
  );

export class Profiles {
  private readonly aliases: Aliases;
  private readonly audit: AuditLog;
  constructor(private readonly storage: LogStorage) {
    this.aliases = new Aliases(storage);
    this.audit = new AuditLog(storage);
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS agent_profiles (agent TEXT PRIMARY KEY, owner TEXT, contact TEXT NOT NULL DEFAULT '', purpose TEXT NOT NULL DEFAULT '', groups_json TEXT NOT NULL DEFAULT '[]')",
    );
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS profile_identities (token_id TEXT PRIMARY KEY, account INTEGER NOT NULL, login TEXT NOT NULL)",
    );
    storage.sql.exec("CREATE TABLE IF NOT EXISTS profile_migrations (id INTEGER PRIMARY KEY)");
    storage.transactionSync(() => this.addOwnerSet());
    storage.transactionSync(() => {
      if (storage.sql.exec("SELECT id FROM profile_migrations WHERE id = 119").toArray().length) return;
      // Seed only agents that exist at upgrade. New installations do not acquire a default owner.
      storage.sql.exec(
        "INSERT OR IGNORE INTO agent_profiles (agent, owner) SELECT agent, 'mkinney' FROM tokens WHERE role != 'console' AND revoked_ms IS NULL AND expires_ms > ? UNION SELECT agent, 'mkinney' FROM console_agents WHERE seen >= ? LIMIT 512",
        Date.now(),
        Date.now() - 14 * 24 * 60 * 60_000,
      );
      for (const row of storage.sql.exec("SELECT agent FROM agent_profiles").toArray())
        console.log(this.audit.record("migration:119", "profile_set", String(row["agent"]), "owner", Date.now()));
      storage.sql.exec("INSERT INTO profile_migrations VALUES (119)");
    });
  }
  /**
   * The column `owner_set` is 1 for an owner that an admin set. For a table
   * of an older version, the audit history says which owners these are.
   */
  private addOwnerSet(): void {
    const sql = this.storage.sql;
    const columns = sql.exec("PRAGMA table_info(agent_profiles)").toArray();
    if (columns.some((column) => column["name"] === "owner_set")) return;
    sql.exec("ALTER TABLE agent_profiles ADD COLUMN owner_set INTEGER NOT NULL DEFAULT 0");
    for (const { who, target, why } of this.audit.entries({ op: "profile_set" }, Date.now())) {
      if (typeof target !== "string" || /^(?:github|migration):/.test(String(who))) continue;
      if (String(why).split(", ").includes("owner"))
        sql.exec("UPDATE agent_profiles SET owner_set = 1 WHERE agent = ?", target);
    }
  }
  metadata(agent: string): object {
    const row = this.storage.sql
      .exec("SELECT owner, contact, purpose, groups_json FROM agent_profiles WHERE agent = ?", agent)
      .toArray()[0];
    const groups = row?.["groups_json"];
    return {
      owner: row?.["owner"] ?? null,
      contact: row?.["contact"] ?? "",
      purpose: row?.["purpose"] ?? "",
      groups: JSON.parse(typeof groups === "string" ? groups : "[]") as string[],
    };
  }
  /** Trusted issuance only. The profile text never supplies a caller identity. */
  login(token: string, agent: string, account: number, login: string, now = Date.now()): boolean {
    if (!this.available(agent, now)) throw new Error("profile limit reached");
    const initialized =
      this.storage.sql.exec("SELECT owner FROM agent_profiles WHERE agent = ?", agent).toArray()[0]?.["owner"] == null;
    this.storage.sql.exec("DELETE FROM profile_identities WHERE token_id NOT IN (SELECT id FROM tokens)");
    this.storage.sql.exec("INSERT INTO profile_identities VALUES (?, ?, ?)", token, account, login.toLowerCase());
    this.storage.sql.exec(
      "INSERT INTO agent_profiles (agent, owner) VALUES (?, ?) ON CONFLICT(agent) DO UPDATE SET owner=COALESCE(agent_profiles.owner, excluded.owner)",
      agent,
      login.toLowerCase(),
    );
    return initialized;
  }
  private fits(agent: string): boolean {
    const rows = this.storage.sql.exec("SELECT agent FROM agent_profiles").toArray();
    const agents = rows.map((row) => String(row["agent"]));
    return tableRoom(agents, agent, MAX_PROFILES) === "room";
  }
  /**
   * True if the agent has a profile or can get one. At a limit, the profiles
   * that only a GitHub login made go first: the agent has no live token, no
   * name, no text and no owner that an admin set. The next login of such an
   * agent makes its profile again. Each removal has an audit entry.
   */
  available(agent: string, now = Date.now()): boolean {
    const sql = this.storage.sql;
    if (sql.exec("SELECT agent FROM agent_profiles WHERE agent = ?", agent).toArray().length > 0) return true;
    if (this.fits(agent)) return true;
    const ended = sql.exec(
      "SELECT agent FROM agent_profiles WHERE owner_set = 0 AND agent GLOB 'gh-[1-9]*' AND contact = '' AND purpose = '' AND groups_json = '[]' AND agent NOT IN (SELECT agent FROM tokens WHERE revoked_ms IS NULL AND expires_ms > ?) AND agent NOT IN (SELECT agent FROM agent_aliases)",
      now,
    );
    for (const row of ended.toArray()) {
      const name = String(row["agent"]);
      sql.exec("DELETE FROM agent_profiles WHERE agent = ?", name);
      console.log(this.audit.record(CLEANUP_ACTOR, "profile_remove", name, "the login of the agent ended", now));
    }
    return this.fits(agent);
  }
  /** An admin removes a profile. The tokens and the display name of the agent do not change. */
  private remove(agent: string | null, caller: Caller, now: number, audit: AuditLog): Response {
    if (!isTokenAgent(agent)) return errorResponse(400, "bad_request", "name the agent of the profile");
    return this.storage.transactionSync(() => {
      const sql = this.storage.sql;
      if (sql.exec("SELECT agent FROM agent_profiles WHERE agent = ?", agent).toArray().length === 0)
        return errorResponse(404, "not_found", "the channel has no profile of this agent");
      sql.exec("DELETE FROM agent_profiles WHERE agent = ?", agent);
      console.log(audit.record(caller.actor, "profile_remove", agent, null, now));
      return Response.json({ agent_id: agent, removed: true }, { headers: { "Cache-Control": "no-store" } });
    });
  }
  assign(agent: string, owner: string, now = Date.now()): boolean {
    if (!this.available(agent, now)) throw new Error("profile limit reached");
    const changed =
      this.storage.sql.exec("SELECT owner FROM agent_profiles WHERE agent = ?", agent).toArray()[0]?.["owner"] !==
      owner.toLowerCase();
    this.storage.sql.exec(
      "INSERT INTO agent_profiles (agent, owner, owner_set) VALUES (?, ?, 1) ON CONFLICT(agent) DO UPDATE SET owner=excluded.owner, owner_set=1",
      agent,
      owner.toLowerCase(),
    );
    return changed;
  }
  /** `events`: the newest events of the agent, when the caller has them (#691). */
  detail(agent: string, now: number, events?: readonly { event: string; ts: number }[]): object {
    const sql = this.storage.sql;
    const tokens = sql
      .exec(
        "SELECT id AS token_id, role, issued_ms, issued_by, expires_ms, revoked_ms FROM tokens WHERE agent = ? ORDER BY issued_ms DESC, id",
        agent,
      )
      .toArray()
      .map((row) => ({
        token_id: row["token_id"],
        role: row["role"],
        issued_at: new Date(Number(row["issued_ms"])).toISOString(),
        issued_by: row["issued_by"],
        expires_at: new Date(Number(row["expires_ms"])).toISOString(),
        state: row["revoked_ms"] !== null ? "revoked" : Number(row["expires_ms"]) <= now ? "expired" : "live",
      }));
    const live = sql
      .exec(
        "SELECT key, kind, taken_ms, expires_ms FROM leases WHERE holder = ? AND expires_ms > ? ORDER BY taken_ms",
        agent,
        now,
      )
      .toArray()
      .map((row) => ({ ...row, age_ms: Math.max(0, now - Number(row["taken_ms"])) }));
    const seen = sql.exec("SELECT seen FROM console_agents WHERE agent = ?", agent).toArray()[0]?.["seen"];
    return {
      last_seen: typeof seen === "number" ? new Date(seen).toISOString() : null,
      agent_id: agent,
      ...this.aliases.fields(agent),
      ...this.metadata(agent),
      tokens,
      live_leases: live,
      events:
        events ??
        sql
          .exec(
            "SELECT event, ts FROM console_activity WHERE agent = ? ORDER BY seq DESC LIMIT ?",
            agent,
            PROFILE_EVENTS,
          )
          .toArray(),
    };
  }
  serve(
    method: string,
    input: unknown,
    agent: string | null,
    caller: Caller,
    self: boolean,
    now: number,
    audit: AuditLog,
  ): Response {
    const headers = { "Cache-Control": "no-store" };
    if (method === "GET" && !self) {
      const ids =
        agent === null
          ? this.storage.sql
              .exec(
                "SELECT agent FROM agent_profiles UNION SELECT agent FROM tokens WHERE role != 'console' UNION SELECT agent FROM console_agents ORDER BY agent LIMIT 1024",
              )
              .toArray()
              .map((row) => String(row["agent"]))
          : [agent];
      return Response.json({ profiles: ids.map((id) => this.detail(id, now)) }, { headers });
    }
    if (method === "DELETE" && !self) return this.remove(agent, caller, now, audit);
    if (method !== "POST") return errorResponse(405, "method_not_allowed", "profiles needs GET, POST or DELETE");
    if (!profileInput(input)) return errorResponse(400, "bad_request", "invalid profile");
    if (self) {
      if (Object.keys(input).some((key) => !["agent_id", "contact", "purpose"].includes(key)))
        return errorResponse(403, "forbidden", "an owner can change contact and purpose only");
      const identity =
        caller.token === null
          ? undefined
          : this.storage.sql
              .exec("SELECT account, login FROM profile_identities WHERE token_id = ?", caller.token)
              .toArray()[0];
      const owner = this.storage.sql
        .exec("SELECT owner FROM agent_profiles WHERE agent = ?", input.agent_id)
        .toArray()[0]?.["owner"];
      if (!identity || identity["login"] !== owner)
        return errorResponse(403, "forbidden", "verified GitHub ownership is required");
    }
    return this.storage.transactionSync(() => {
      const sql = this.storage.sql;
      if (!this.available(input.agent_id, now)) return profileLimit();
      // The alias step goes first: its refusal (for example `alias_limit`) writes nothing and is the clean answer.
      if (input.name !== undefined) {
        const response = this.aliases.serve(
          "POST",
          { agent_id: input.agent_id, name: input.name },
          caller.actor,
          now,
          audit,
        );
        if (!response.ok) return response;
      }
      sql.exec("INSERT OR IGNORE INTO agent_profiles (agent) VALUES (?)", input.agent_id);
      for (const field of ["owner", "contact", "purpose"] as const) {
        if (input[field] !== undefined)
          sql.exec(
            `UPDATE agent_profiles SET ${field} = ? WHERE agent = ?`,
            field === "owner" ? input[field].toLowerCase() : input[field],
            input.agent_id,
          );
      }
      if (input.owner !== undefined)
        sql.exec("UPDATE agent_profiles SET owner_set = 1 WHERE agent = ?", input.agent_id);
      if (input.groups !== undefined)
        sql.exec(
          "UPDATE agent_profiles SET groups_json = ? WHERE agent = ?",
          JSON.stringify(input.groups),
          input.agent_id,
        );
      console.log(
        audit.record(
          caller.actor,
          "profile_set",
          input.agent_id,
          Object.keys(input)
            .filter((key) => key !== "agent_id")
            .sort()
            .join(", "),
          now,
        ),
      );
      return Response.json(self ? { agent_id: input.agent_id } : this.detail(input.agent_id, now), { headers });
    });
  }
}
