// The status of each agent loop and its last session result (NeoTech/agent-swarm#268); Cloudflare Durable Objects SQLite docs, RFC 3339 times, broker clock only.
import type { LogStorage } from "./log.js";
import { RETENTION_MS, type Result, refusalResponse, refuse } from "./protocol.js";
import { isReason } from "./token_rules.js";

/** Each state that an agent can report. `ready` and `waiting` are also the preflight result of #265. */
export const STATUS_STATES = ["session", "sleeping", "limited", "stopped", "waiting", "ready"] as const;
export type StatusState = (typeof STATUS_STATES)[number];

/** A status without an `until` time is stale after this; one with `until` is stale after that time (the 4-hour claim rule of AGENTS.md). */
export const STATUS_STALE_MS = 4 * 60 * 60 * 1000;
/** The latest `until` time that the broker accepts: 30 days after the broker clock. */
export const MAX_UNTIL_MS = 30 * 24 * 60 * 60 * 1000;

const SET_KEYS = new Set(["state", "until", "text", "last_result"]);
const RFC3339 = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}(?::\d{2}(?:\.\d{1,9})?)?(?:Z|[+-]\d{2}:\d{2})$/;

/** A validated status change: a new state, or a clear (`clear`), optionally only from one state (`only`). */
export type StatusInput =
  | { op: "set"; state: StatusState; until: number | null; text: string | null; last_result: string | null }
  | { op: "clear"; only: StatusState | null };

/** The status of one agent as the console snapshot shows it. `state` is null after a clear that kept a result. */
export interface StatusView {
  state: StatusState | null;
  since: string;
  until: string | null;
  text: string | null;
  last_result: string | null;
  stale: boolean;
}

export function isStatusState(value: unknown): value is StatusState {
  return typeof value === "string" && (STATUS_STATES as readonly string[]).includes(value);
}

const BAD = (message: string): Result<StatusInput> => refuse(400, "bad_request", message);

/** Check a status change. The Worker runs it at the edge, and the channel object runs it again. */
export function parseStatusInput(value: unknown, now: number): Result<StatusInput> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return BAD("the status must be an object");
  const record = value as Record<string, unknown>;
  if (record["op"] === "clear") {
    if (Object.keys(record).some((key) => key !== "op" && key !== "only"))
      return BAD("a status clear takes only the field only");
    const only = record["only"] ?? null;
    if (only !== null && !isStatusState(only)) return BAD(`only must be one of ${STATUS_STATES.join(", ")}`);
    return { ok: true, value: { op: "clear", only } };
  }
  const keys = Object.keys(record).filter((key) => key !== "op");
  if (record["op"] !== undefined && record["op"] !== "set") return BAD('op must be "set" or "clear"');
  if (keys.some((key) => !SET_KEYS.has(key))) return BAD("the status takes state, until, text and last_result only");
  const state = record["state"];
  if (!isStatusState(state)) return BAD(`state must be one of ${STATUS_STATES.join(", ")}`);
  let until: number | null = null;
  if (record["until"] !== undefined) {
    const text = record["until"];
    until = typeof text === "string" && RFC3339.test(text) ? Date.parse(text) : NaN;
    if (!Number.isFinite(until)) return BAD("until must be an RFC 3339 time with a time zone");
    if (until > now + MAX_UNTIL_MS) return BAD("until must be at most 30 days after the broker time");
  }
  for (const key of ["text", "last_result"])
    if (record[key] !== undefined && !isReason(record[key]))
      return BAD(`${key} must be one line of 1 to 200 characters with no token`);
  const text = (record["text"] as string | undefined) ?? null;
  const last_result = (record["last_result"] as string | undefined) ?? null;
  return { ok: true, value: { op: "set", state, until, text, last_result } };
}

/** The status table of one channel. One row for each agent: a new status replaces the old one. */
export class AgentStatus {
  constructor(private readonly storage: LogStorage) {
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS agent_status (agent TEXT PRIMARY KEY, state TEXT, until_ms INTEGER, text TEXT, last_result TEXT, set_ms INTEGER NOT NULL)",
    );
  }

  /** Delete the status of an agent that did nothing for the retention time. */
  purge(now: number): void {
    this.storage.sql.exec("DELETE FROM agent_status WHERE set_ms < ?", now - RETENTION_MS);
  }

  /** The status of each agent, by agent id, as the console shows it. */
  views(now: number): Map<string, StatusView> {
    const rows = this.storage.sql.exec("SELECT * FROM agent_status").toArray();
    return new Map(rows.map((row) => [String(row["agent"]), statusView(row, now)]));
  }

  /** Change the status of the caller. The holder of the status is the agent of the token, never a field. */
  serve(agent: string, value: unknown, now: number): Response {
    const input = parseStatusInput(value, now);
    if (!input.ok) return refusalResponse(input.refusal);
    const sql = this.storage.sql;
    if (input.value.op === "clear") {
      const only = input.value.only;
      const old = sql.exec("SELECT state FROM agent_status WHERE agent = ?", agent).toArray()[0];
      const cleared = old !== undefined && old["state"] !== null && (only === null || old["state"] === only);
      if (cleared)
        sql.exec(
          "UPDATE agent_status SET state = NULL, until_ms = NULL, text = NULL, set_ms = ? WHERE agent = ?",
          now,
          agent,
        );
      return Response.json({ cleared, status: this.views(now).get(agent) ?? null });
    }
    const { state, until, text, last_result } = input.value;
    sql.exec(
      "INSERT INTO agent_status VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT(agent) DO UPDATE SET state = excluded.state, until_ms = excluded.until_ms, text = excluded.text, last_result = COALESCE(excluded.last_result, agent_status.last_result), set_ms = excluded.set_ms",
      agent,
      state,
      until,
      text,
      last_result,
      now,
    );
    return Response.json({ status: this.views(now).get(agent) ?? null });
  }
}

/** One stored row as the console shows it. Only the broker clock decides on stale. */
export function statusView(row: Record<string, unknown>, now: number): StatusView {
  const state = isStatusState(row["state"]) ? row["state"] : null;
  const set = Number(row["set_ms"]);
  const until = typeof row["until_ms"] === "number" ? row["until_ms"] : null;
  const text = (value: unknown): string | null => (typeof value === "string" ? value : null);
  return {
    state,
    since: new Date(set).toISOString(),
    until: until === null ? null : new Date(until).toISOString(),
    text: text(row["text"]),
    last_result: text(row["last_result"]),
    // A status with an until time is stale after it; a status without one is stale after the 4-hour limit.
    stale: state !== null && (until !== null ? now > until : now - set > STATUS_STALE_MS),
  };
}
