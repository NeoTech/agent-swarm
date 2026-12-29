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

/** The default stall limit of a watched session, in minutes (NeoTech/agent-swarm#387). 0 turns the rule off. */
export const DEFAULT_STALL_MIN = 20;
/** The largest stall limit that the broker accepts, in minutes (one day). */
export const MAX_STALL_MIN = 24 * 60;
/** The monitor reports at each heartbeat (5 minutes); a lower limit would show a false stall. 0 stays: off. */
export const MIN_STALL_MIN = 5;
/** The oldest progress age that the broker accepts, in seconds (one day). */
const MAX_PROGRESS_AGE_S = 24 * 60 * 60;

const SET_KEYS = new Set(["state", "until", "text", "last_result", "watch", "stall_min"]);
const RFC3339 = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}(?::\d{2}(?:\.\d{1,9})?)?(?:Z|[+-]\d{2}:\d{2})$/;

/** A validated status change: a new state, or a clear (`clear`), optionally only from one state (`only`). */
export type StatusInput =
  | {
      op: "set";
      state: StatusState;
      until: number | null;
      text: string | null;
      last_result: string | null;
      /** The stall limit in minutes when the session has a watch file, else null (#387). */
      stall_min: number | null;
    }
  | { op: "progress"; age_s: number }
  | { op: "clear"; only: StatusState | null };

/** The status of one agent as the console snapshot shows it. `state` is null after a clear that kept a result. */
export interface StatusView {
  state: StatusState | null;
  since: string;
  until: string | null;
  text: string | null;
  last_result: string | null;
  stale: boolean;
  /** #387: the session has a watch file and its progress is older than the stall limit. Only the broker clock decides it. */
  stalled: boolean;
  /** #387: the last progress of a watched session (the later of the reported progress and the set time); null without a watch. */
  progress_at: string | null;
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
  if (record["op"] === "progress") {
    if (Object.keys(record).some((key) => key !== "op" && key !== "age_s"))
      return BAD("a progress report takes only the field age_s");
    const age = record["age_s"];
    if (typeof age !== "number" || !Number.isInteger(age) || age < 0 || age > MAX_PROGRESS_AGE_S)
      return BAD("age_s must be a whole number of seconds from 0 to 86400");
    return { ok: true, value: { op: "progress", age_s: age } };
  }
  const keys = Object.keys(record).filter((key) => key !== "op");
  if (record["op"] !== undefined && record["op"] !== "set") return BAD('op must be "set", "clear" or "progress"');
  if (keys.some((key) => !SET_KEYS.has(key)))
    return BAD("the status takes state, until, text, last_result, watch and stall_min only");
  const state = record["state"];
  if (!isStatusState(state)) return BAD(`state must be one of ${STATUS_STATES.join(", ")}`);
  let until: number | null = null;
  if (record["until"] !== undefined) {
    const text = record["until"];
    until = typeof text === "string" && RFC3339.test(text) ? Date.parse(text) : NaN;
    if (!Number.isFinite(until)) return BAD("until must be an RFC 3339 time with a time zone");
    if (until > now + MAX_UNTIL_MS) return BAD("until must be at most 30 days after the broker time");
  }
  let stall_min: number | null = null;
  const watch = record["watch"];
  if (watch !== undefined && typeof watch !== "boolean") return BAD("watch must be true or false");
  if (record["stall_min"] !== undefined) {
    const limit = record["stall_min"];
    if (
      typeof limit !== "number" ||
      !Number.isInteger(limit) ||
      (limit !== 0 && limit < MIN_STALL_MIN) ||
      limit > MAX_STALL_MIN
    )
      return BAD("stall_min must be 0 (off) or a whole number of minutes from 5 to 1440");
    if (watch !== true) return BAD("stall_min needs watch");
    stall_min = limit;
  }
  if (watch === true) {
    if (state !== "session") return BAD("watch is only for the state session");
    stall_min ??= DEFAULT_STALL_MIN;
  }
  for (const key of ["text", "last_result"])
    if (record[key] !== undefined && !isReason(record[key]))
      return BAD(`${key} must be one line of 1 to 200 characters with no token`);
  const text = (record["text"] as string | undefined) ?? null;
  const last_result = (record["last_result"] as string | undefined) ?? null;
  return { ok: true, value: { op: "set", state, until, text, last_result, stall_min } };
}

/** The status table of one channel. One row for each agent: a new status replaces the old one. */
export class AgentStatus {
  constructor(private readonly storage: LogStorage) {
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS agent_status (agent TEXT PRIMARY KEY, state TEXT, until_ms INTEGER, text TEXT, last_result TEXT, set_ms INTEGER NOT NULL)",
    );
    // #387: the stall limit (null = no watch file) and the last reported progress. Additive migration.
    const columns = new Set(
      storage.sql
        .exec("PRAGMA table_info(agent_status)")
        .toArray()
        .map((row) => row["name"]),
    );
    if (!columns.has("stall_min")) storage.sql.exec("ALTER TABLE agent_status ADD COLUMN stall_min INTEGER");
    if (!columns.has("progress_ms")) storage.sql.exec("ALTER TABLE agent_status ADD COLUMN progress_ms INTEGER");
  }

  /** Delete the status of an agent that did nothing for the retention time. */
  purge(now: number): void {
    this.storage.sql.exec("DELETE FROM agent_status WHERE set_ms < ?", now - RETENTION_MS);
  }

  /** The status of each agent, by agent id, as the console shows it. */
  views(now: number): Map<string, StatusView> {
    const rows = this.storage.sql.exec("SELECT * FROM agent_status WHERE set_ms >= ?", now - RETENTION_MS).toArray();
    return new Map(rows.map((row) => [String(row["agent"]), statusView(row, now)]));
  }

  /** The agents with a stalled session (#387), for the presence route. */
  stalled(now: number): Set<string> {
    return new Set([...this.views(now)].filter(([, view]) => view.stalled).map(([agent]) => agent));
  }

  /** Change the status of the caller. The holder of the status is the agent of the token, never a field. */
  serve(agent: string, value: unknown, now: number): Response {
    const input = parseStatusInput(value, now);
    if (!input.ok) return refusalResponse(input.refusal);
    const sql = this.storage.sql;
    if (input.value.op === "progress") {
      // The monitor sends an age, never a time: the broker clock gives the progress time (#387).
      const row = sql
        .exec("SELECT state, stall_min, progress_ms FROM agent_status WHERE agent = ?", agent)
        .toArray()[0];
      const watched = row !== undefined && row["state"] === "session" && row["stall_min"] !== null;
      if (watched) {
        const at = now - input.value.age_s * 1000;
        const old = typeof row["progress_ms"] === "number" ? row["progress_ms"] : 0;
        if (at > old) sql.exec("UPDATE agent_status SET progress_ms = ? WHERE agent = ?", at, agent);
      }
      return Response.json({ applied: watched, status: this.views(now).get(agent) ?? null });
    }
    if (input.value.op === "clear") {
      const only = input.value.only;
      const old = sql.exec("SELECT state FROM agent_status WHERE agent = ?", agent).toArray()[0];
      const cleared = old !== undefined && old["state"] !== null && (only === null || old["state"] === only);
      if (cleared)
        sql.exec(
          "UPDATE agent_status SET state = NULL, until_ms = NULL, text = NULL, stall_min = NULL, progress_ms = NULL, set_ms = ? WHERE agent = ?",
          now,
          agent,
        );
      return Response.json({ cleared, status: this.views(now).get(agent) ?? null });
    }
    const { state, until, text, last_result, stall_min } = input.value;
    sql.exec(
      "INSERT INTO agent_status (agent, state, until_ms, text, last_result, set_ms, stall_min, progress_ms) VALUES (?, ?, ?, ?, ?, ?, ?, NULL) ON CONFLICT(agent) DO UPDATE SET state = excluded.state, until_ms = excluded.until_ms, text = excluded.text, last_result = COALESCE(excluded.last_result, agent_status.last_result), set_ms = excluded.set_ms, stall_min = excluded.stall_min, progress_ms = NULL",
      agent,
      state,
      until,
      text,
      last_result,
      now,
      stall_min,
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
  const stallMin = typeof row["stall_min"] === "number" ? row["stall_min"] : null;
  const reported = typeof row["progress_ms"] === "number" ? row["progress_ms"] : 0;
  const progress = Math.max(reported, set);
  const watched = state === "session" && stallMin !== null;
  return {
    state,
    since: new Date(set).toISOString(),
    until: until === null ? null : new Date(until).toISOString(),
    text: text(row["text"]),
    last_result: text(row["last_result"]),
    // A status with an until time is stale after it; a status without one is stale after the 4-hour limit.
    // A watched session is stalled when the progress is older than the limit; a limit of 0 turns the rule off.
    stalled: watched && stallMin > 0 && now - progress > stallMin * 60_000,
    progress_at: watched ? new Date(progress).toISOString() : null,
    stale: state !== null && (until !== null ? now > until : now - set > STATUS_STALE_MS),
  };
}
