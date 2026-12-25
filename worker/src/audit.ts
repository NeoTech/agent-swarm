// Audit lines of the broker log: who did what, why and when, for each forced release, token issue, token revoke and kill switch (docs/permissions.md, section 5); NeoTech/agent-swarm#24, NeoTech/agent-swarm#19 (item 3), NeoTech/agent-swarm#155 (channel history, retention and filters), NeoTech/agent-swarm#164 (answer limit). The line is one JSON object after a fixed prefix, as the structured logs of Cloudflare Workers read it.

import type { LogStorage } from "./log.js";
import { type Result, refusalResponse, refuse } from "./protocol.js";
import { DAY_MS, scrubTokens } from "./token_rules.js";
import { isAgentId } from "./validate.js";

/** The most activity entries (commands, messages, releases, aliases) that one channel keeps. The oldest entry goes first. */
export const MAX_AUDIT_ENTRIES = 5000;
/** The most security entries (tokens, logins, profiles) that one channel keeps. Activity entries never push them out. */
export const MAX_SECURITY_ENTRIES = 20000;
/** The channel keeps an entry this long. A read never shows an older entry. */
export const AUDIT_RETENTION_MS = 30 * DAY_MS;
/** The most entries in one answer of the audit route; a `limit` can ask for fewer (NeoTech/agent-swarm#164). */
export const MAX_AUDIT_LIMIT = 5000;
/** The entries in one answer when the query has no `limit`. */
export const DEFAULT_AUDIT_LIMIT = 1000;
/** The most bytes of entries in one answer. The CLI reads at most 8 MiB, so the answer stays below it. */
export const MAX_AUDIT_ANSWER_BYTES = 4 * 1024 * 1024;
/** Each write deletes expired entries among this many of the oldest entries. */
const PRUNE_BATCH = 64;

/** The operations that get an audit line. A role change is a `token_revoke` and a `token_issue`. */
export const AUDIT_OPERATIONS = [
  "profile_set",
  "profile_remove",
  "alias_set",
  "alias_remove",
  "console_login",
  "console_message",
  "command",
  "forced_release",
  "merge_hold",
  "token_issue",
  "token_revoke",
  "kill_switch",
  "token_login",
  "console_allow",
  "console_deny",
  "console_suspend",
  "console_resume",
  // One entry for each renewal of the GitHub sign-in of a console session (NeoTech/agent-swarm#381).
  "console_renew",
  "access_request",
  "access_approve",
  "access_deny",
  "access_revoke",
  "churn_clear",
  // The channel notes and their agent id pattern (NeoTech/agent-swarm#338).
  "notes_set",
  // The process version of the channel (NeoTech/agent-swarm#517).
  "process_set",
  // The queue rules and the admin cancel of the entry of a different agent (NeoTech/agent-swarm#334).
  "queue_rules",
  "queue_cancel",
  // The merge train (NeoTech/agent-swarm#349): a train stop, an admin gate result and an admin solo clear.
  "train_stop",
  "train_result",
  "queue_solo",
  // Runner enrolment (NeoTech/agent-swarm#304). No entry has a secret, an unlock key or a full object id.
  "runner_config",
  "runner_enrol",
  "runner_approve",
  "runner_grant",
  "runner_revoke",
  "runner_remove",
  "runner_gone",
  "runner_labels",
  "runner_secret_store",
  "runner_secret_pickup",
  "runner_secret_refused",
  "runner_secret_expire",
  "runner_secret_cancel",
] as const;
export type AuditWhat = (typeof AUDIT_OPERATIONS)[number];

/** The operations whose entries have their own table and cap (NeoTech/agent-swarm#155). */
const SECURITY_OPERATIONS: ReadonlySet<AuditWhat> = new Set([
  "profile_set",
  "profile_remove",
  "console_login",
  "token_issue",
  "token_revoke",
  "kill_switch",
  "token_login",
  "console_allow",
  "console_deny",
  "console_suspend",
  "console_resume",
  "access_request",
  "access_approve",
  "access_deny",
  "access_revoke",
  ...AUDIT_OPERATIONS.filter((operation) => operation.startsWith("runner_")),
]);
/** The table of each class and its cap. `audit_entries` also keeps the security entries from before the split. */
const TABLES = [
  { name: "audit_entries", cap: MAX_AUDIT_ENTRIES },
  { name: "audit_security", cap: MAX_SECURITY_ENTRIES },
] as const;

/** The start of each audit line. A log search for this text finds each of them. */
export const AUDIT_PREFIX = "coor: audit ";

/** Token audit details use the channel key and public token ids. */
interface TokenAudit {
  channel: string;
  token_ids: string[];
}

/** The filters of a history read. Each one is optional. */
export interface AuditFilter {
  /** Entries at or after this time of the broker clock (ms). It is never before the retention time. */
  since?: number;
  /** Entries whose actor or target names this agent. */
  agent?: string;
  /** Entries of this operation. */
  op?: AuditWhat;
  /** The most entries in the answer, 1 to MAX_AUDIT_LIMIT. Without it, DEFAULT_AUDIT_LIMIT. */
  limit?: number;
}

const ISO_TIME = /^\d{4}-\d{2}-\d{2}(?:T\d{2}:\d{2}(?::\d{2}(?:\.\d{1,3})?)?Z)?$/;
const DURATION = /^([1-9]\d{0,4})([mhd])$/;
const LIMIT = /^[1-9]\d{0,3}$/;
const UNIT_MS: Record<string, number> = { m: 60 * 1000, h: 60 * 60 * 1000, d: DAY_MS };

/** The time of a UTC text, or NaN. A date that does not exist (2026-02-31, 24:00) is NaN. */
function utcTime(value: string): number {
  const at = ISO_TIME.test(value) ? Date.parse(value) : NaN;
  return Number.isFinite(at) && new Date(at).toISOString().startsWith(value.replace(/Z$/, "")) ? at : NaN;
}

/**
 * Read `since`, `agent`, `op` and `limit` of an audit query. Any other parameter, or a repeated one, is refused.
 * An age counts back from `now`. A time before the retention time becomes the retention time.
 */
export function parseAuditQuery(params: URLSearchParams, now: number): Result<AuditFilter> {
  const filter: AuditFilter = {};
  const seen = new Set<string>();
  for (const [key, value] of params) {
    if (seen.has(key)) return refuse(400, "bad_request", `the audit query has ${key} two times`);
    seen.add(key);
    if (key === "since") {
      const duration = DURATION.exec(value);
      const at = duration !== null ? now - Number(duration[1]) * (UNIT_MS[duration[2] ?? ""] ?? 0) : utcTime(value);
      if (!Number.isFinite(at))
        return refuse(400, "bad_request", "since must be a UTC time (2026-12-01T10:00Z) or an age (30m, 12h, 7d)");
      filter.since = Math.max(at, now - AUDIT_RETENTION_MS);
    } else if (key === "agent") {
      if (!isAgentId(value)) return refuse(400, "bad_request", "agent must be an agent id");
      filter.agent = value;
    } else if (key === "op") {
      if (!(AUDIT_OPERATIONS as readonly string[]).includes(value))
        return refuse(400, "bad_request", `op must be one of: ${AUDIT_OPERATIONS.join(", ")}`);
      filter.op = value as AuditWhat;
    } else if (key === "limit") {
      if (!LIMIT.test(value) || Number(value) > MAX_AUDIT_LIMIT)
        return refuse(400, "bad_request", `limit must be a number from 1 to ${MAX_AUDIT_LIMIT}`);
      filter.limit = Number(value);
    } else {
      return refuse(400, "bad_request", "the audit route takes only since, agent, op and limit");
    }
  }
  return { ok: true, value: filter };
}

/** The same filter as a query text for the channel object: empty, or `?` and the parameters. */
export function auditQueryText(filter: AuditFilter): string {
  const params = new URLSearchParams();
  // An absolute time: the object reads the same time, also for an age of more than 30 days.
  if (filter.since !== undefined) params.set("since", new Date(filter.since).toISOString());
  if (filter.agent !== undefined) params.set("agent", filter.agent);
  if (filter.op !== undefined) params.set("op", filter.op);
  if (filter.limit !== undefined) params.set("limit", String(filter.limit));
  const text = params.toString();
  return text === "" ? "" : `?${text}`;
}

const utf8 = new TextEncoder();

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
    for (const table of TABLES)
      storage.sql.exec(`CREATE TABLE IF NOT EXISTS ${table.name} (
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
    const { name, cap } = TABLES[SECURITY_OPERATIONS.has(what) ? 1 : 0];
    this.storage.sql.exec(`INSERT INTO ${name} (entry) VALUES (?)`, entry);
    this.storage.sql.exec(`DELETE FROM ${name} WHERE seq <= (SELECT MAX(seq) FROM ${name}) - ?`, cap);
    // The entries are in time order, so the expired entries are among the oldest.
    for (const table of TABLES)
      this.storage.sql.exec(
        `DELETE FROM ${table.name} WHERE seq IN (SELECT seq FROM ${table.name} ORDER BY seq LIMIT ?) AND json_extract(entry, '$.when') < ?`,
        PRUNE_BATCH,
        new Date(when - AUDIT_RETENTION_MS).toISOString(),
      );
    return AUDIT_PREFIX + entry;
  }

  /** The entries that match the filter, the newest first. An entry older than the retention time is never shown. */
  entries(filter: AuditFilter, now: number, agentTokens?: ReadonlySet<string>): Record<string, unknown>[] {
    const from = new Date(Math.max(now - AUDIT_RETENTION_MS, filter.since ?? 0)).toISOString();
    // Each table is in time order. A stable sort on `when` merges them, the newest first.
    const rows = TABLES.flatMap((table) =>
      this.storage.sql
        .exec(`SELECT entry FROM ${table.name} WHERE json_extract(entry, '$.when') >= ? ORDER BY seq DESC`, from)
        .toArray(),
    );
    const entries: Record<string, unknown>[] = [];
    for (const row of rows) {
      const text = row["entry"];
      if (typeof text !== "string") continue;
      const entry = JSON.parse(text) as Record<string, unknown>;
      if (filter.op !== undefined && entry["what"] !== filter.op) continue;
      if (filter.agent !== undefined && !namesAgent(entry, filter.agent) && !holdsTokenOf(entry, agentTokens)) continue;
      entries.push(entry);
    }
    const when = (entry: Record<string, unknown>): string => String(entry["when"]);
    return entries.sort((a, b) => (when(a) < when(b) ? 1 : when(a) > when(b) ? -1 : 0));
  }

  /**
   * The answer of the audit route: the newest filtered entries, or the refusal of a bad query.
   * The answer has at most `limit` entries and MAX_AUDIT_ANSWER_BYTES of entries. `more` is true when it leaves out a match.
   */
  serve(params: URLSearchParams, now: number, tokenIdsOf: (agent: string) => string[]): Response {
    const filter = parseAuditQuery(params, now);
    if (!filter.ok) return refusalResponse(filter.refusal);
    const agent = filter.value.agent;
    const tokenIds = agent === undefined ? undefined : new Set(tokenIdsOf(agent));
    const matches = this.entries(filter.value, now, tokenIds);
    const limit = filter.value.limit ?? DEFAULT_AUDIT_LIMIT;
    const entries: Record<string, unknown>[] = [];
    let bytes = 0;
    for (const entry of matches) {
      if (entries.length >= limit) break;
      bytes += utf8.encode(JSON.stringify(entry)).length + 1;
      if (bytes > MAX_AUDIT_ANSWER_BYTES) break;
      entries.push(entry);
    }
    return Response.json(
      { entries, more: entries.length < matches.length },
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
