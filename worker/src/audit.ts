// Audit lines of the broker log: who did what, why and when, for each forced release, token issue, token revoke and kill switch (docs/permissions.md, section 5); NeoTech/agent-swarm#24, NeoTech/agent-swarm#19 (item 3), NeoTech/agent-swarm#155 (channel history, retention and filters). The line is one JSON object after a fixed prefix, as the structured logs of Cloudflare Workers read it.

import type { LogStorage } from "./log.js";
import { type Result, refusalResponse, refuse } from "./protocol.js";
import { DAY_MS, scrubTokens } from "./token_rules.js";
import { isAgentId } from "./validate.js";

/** The most entries that one channel keeps. The oldest entry goes first. */
export const MAX_AUDIT_ENTRIES = 5000;
/** The channel keeps an entry this long. A read never shows an older entry. */
export const AUDIT_RETENTION_MS = 30 * DAY_MS;
/** Each write deletes expired entries among this many of the oldest entries. */
const PRUNE_BATCH = 64;

/** The operations that get an audit line. A role change is a `token_revoke` and a `token_issue`. */
export const AUDIT_OPERATIONS = [
  "profile_set",
  "alias_set",
  "alias_remove",
  "console_login",
  "console_message",
  "command",
  "forced_release",
  "token_issue",
  "token_revoke",
  "kill_switch",
  "token_login",
] as const;
export type AuditWhat = (typeof AUDIT_OPERATIONS)[number];

/** The start of each audit line. A log search for this text finds each of them. */
export const AUDIT_PREFIX = "coor: audit ";

/** Token audit details use the channel key and public token ids. */
interface TokenAudit {
  channel: string;
  token_ids: string[];
}

/** The filters of a history read. Each one is optional. */
export interface AuditFilter {
  /** Entries at or after this time (ms), or this long before the broker clock. */
  since?: { at: number } | { ago: number };
  /** Entries whose actor or target names this agent. */
  agent?: string;
  /** Entries of this operation. */
  op?: AuditWhat;
}

const ISO_TIME = /^\d{4}-\d{2}-\d{2}(?:T\d{2}:\d{2}(?::\d{2}(?:\.\d{1,3})?)?Z)?$/;
const DURATION = /^([1-9]\d{0,4})([mhd])$/;
const UNIT_MS: Record<string, number> = { m: 60 * 1000, h: 60 * 60 * 1000, d: DAY_MS };

/** Read `since`, `agent` and `op` of an audit query. Any other parameter, or a repeated one, is refused. */
export function parseAuditQuery(params: URLSearchParams): Result<AuditFilter> {
  const filter: AuditFilter = {};
  const seen = new Set<string>();
  for (const [key, value] of params) {
    if (seen.has(key)) return refuse(400, "bad_request", `the audit query has ${key} two times`);
    seen.add(key);
    if (key === "since") {
      const duration = DURATION.exec(value);
      if (duration !== null) {
        filter.since = { ago: Number(duration[1]) * (UNIT_MS[duration[2] ?? ""] ?? 0) };
        continue;
      }
      const at = ISO_TIME.test(value) ? Date.parse(value) : NaN;
      if (!Number.isFinite(at))
        return refuse(400, "bad_request", "since must be a UTC time (2026-12-01T10:00Z) or an age (30m, 12h, 7d)");
      filter.since = { at };
    } else if (key === "agent") {
      if (!isAgentId(value)) return refuse(400, "bad_request", "agent must be an agent id");
      filter.agent = value;
    } else if (key === "op") {
      if (!(AUDIT_OPERATIONS as readonly string[]).includes(value))
        return refuse(400, "bad_request", `op must be one of: ${AUDIT_OPERATIONS.join(", ")}`);
      filter.op = value as AuditWhat;
    } else {
      return refuse(400, "bad_request", "the audit route takes only since, agent and op");
    }
  }
  return { ok: true, value: filter };
}

/** The same filter as a query text for the channel object: empty, or `?` and the parameters. */
export function auditQueryText(filter: AuditFilter): string {
  const params = new URLSearchParams();
  if (filter.since !== undefined)
    params.set(
      "since",
      "at" in filter.since ? new Date(filter.since.at).toISOString() : `${Math.round(filter.since.ago / 60000)}m`,
    );
  if (filter.agent !== undefined) params.set("agent", filter.agent);
  if (filter.op !== undefined) params.set("op", filter.op);
  const text = params.toString();
  return text === "" ? "" : `?${text}`;
}

/** True if the actor or the target of the entry names `agent`, as a whole word. */
function namesAgent(entry: Record<string, unknown>, agent: string): boolean {
  return [entry["who"], entry["target"]]
    .filter((value): value is string => typeof value === "string")
    .flatMap((value) => value.split(/[\s()]+/))
    .map((word) => word.replace(/:$/, "").replace(/^web-console:/, "web-console-"))
    .includes(agent);
}

/** True if the entry is about one of the token ids. */
function holdsTokenOf(entry: Record<string, unknown>, ids: ReadonlySet<string> | undefined): boolean {
  const list = entry["token_ids"];
  return ids !== undefined && Array.isArray(list) && list.some((id) => typeof id === "string" && ids.has(id));
}

/** Channel audit history. The caller writes entries in the transaction for the operation. */
export class AuditLog {
  constructor(private readonly storage: LogStorage) {
    storage.sql.exec(`CREATE TABLE IF NOT EXISTS audit_entries (
      seq INTEGER PRIMARY KEY,
      entry TEXT NOT NULL
    )`);
  }

  /** Store one entry and return its log line. No text of the token form is stored or returned. */
  record(
    who: string,
    what: AuditWhat,
    target: string,
    why: string | null | undefined,
    when: number,
    tokens?: TokenAudit,
  ): string {
    const entry = JSON.stringify({
      who: scrubTokens(who),
      what,
      target: scrubTokens(target),
      why: scrubTokens(why ?? ""),
      when: new Date(when).toISOString(),
      ...tokens,
    });
    this.storage.sql.exec("INSERT INTO audit_entries (entry) VALUES (?)", entry);
    this.storage.sql.exec(
      "DELETE FROM audit_entries WHERE seq <= (SELECT MAX(seq) FROM audit_entries) - ?",
      MAX_AUDIT_ENTRIES,
    );
    // The entries are in time order, so the expired entries are among the oldest.
    this.storage.sql.exec(
      "DELETE FROM audit_entries WHERE seq IN (SELECT seq FROM audit_entries ORDER BY seq LIMIT ?) AND json_extract(entry, '$.when') < ?",
      PRUNE_BATCH,
      new Date(when - AUDIT_RETENTION_MS).toISOString(),
    );
    return AUDIT_PREFIX + entry;
  }

  /** The entries that match the filter, the newest first. An entry older than the retention time is never shown. */
  entries(filter: AuditFilter, now: number, agentTokens?: ReadonlySet<string>): Record<string, unknown>[] {
    let from = now - AUDIT_RETENTION_MS;
    if (filter.since !== undefined)
      from = Math.max(from, "at" in filter.since ? filter.since.at : now - filter.since.ago);
    const rows = this.storage.sql
      .exec(
        "SELECT entry FROM audit_entries WHERE json_extract(entry, '$.when') >= ? ORDER BY seq DESC",
        new Date(from).toISOString(),
      )
      .toArray();
    const entries: Record<string, unknown>[] = [];
    for (const row of rows) {
      const text = row["entry"];
      if (typeof text !== "string") continue;
      const entry = JSON.parse(text) as Record<string, unknown>;
      if (filter.op !== undefined && entry["what"] !== filter.op) continue;
      if (filter.agent !== undefined && !namesAgent(entry, filter.agent) && !holdsTokenOf(entry, agentTokens)) continue;
      entries.push(entry);
    }
    return entries;
  }

  /** The answer of the audit route: the filtered entries, or the refusal of a bad query. */
  serve(params: URLSearchParams, now: number, tokenIdsOf: (agent: string) => string[]): Response {
    const filter = parseAuditQuery(params);
    if (!filter.ok) return refusalResponse(filter.refusal);
    const agent = filter.value.agent;
    const tokenIds = agent === undefined ? undefined : new Set(tokenIdsOf(agent));
    return Response.json(
      { entries: this.entries(filter.value, now, tokenIds) },
      { headers: { "Cache-Control": "no-store" } },
    );
  }

  /** The reason of the revoke of each token id in the kept history. */
  revokeReasons(now: number): Map<string, string> {
    const reasons = new Map<string, string>();
    for (const op of ["token_revoke", "kill_switch"] as const) {
      for (const entry of this.entries({ op }, now)) {
        const why = entry["why"];
        const ids = entry["token_ids"];
        if (typeof why !== "string" || why === "" || !Array.isArray(ids)) continue;
        for (const id of ids) if (typeof id === "string" && !reasons.has(id)) reasons.set(id, why);
      }
    }
    return reasons;
  }
}
