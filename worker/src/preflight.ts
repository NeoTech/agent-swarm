// Agent preflight status (NeoTech/agent-swarm#265): the last `coor preflight` result of each agent; Cloudflare Durable Objects SQLite storage; rule in docs/protocol.md, section 25.
import { ENDPOINT_RETRY, type ModelRecord, endpointDown, parseModel } from "./agent_model.js";
import type { LogStorage } from "./log.js";
import { RETENTION_MS, errorResponse, refusalResponse } from "./protocol.js";
import { type Caller, holdsToken } from "./token_rules.js";

export type PreflightLevel = "full" | "review-only";

/** One stored preflight result. `level` is set for READY, `reason` and `retry` for WAIT. */
export interface PreflightStatus {
  result: "ready" | "wait";
  level: PreflightLevel | null;
  reason: string | null;
  retry: number | null;
  /** The broker time of the report (ISO 8601). */
  at: string;
  /** Issue #355: the model of the agent and its endpoint state. Absent when the report gives no model. */
  model?: ModelRecord;
}

/** The longest reason text in Unicode code points, as the CLI counts it. A longer reason is refused, not cut. */
export const MAX_REASON = 200;
/** The longest retry time: one day. */
export const MAX_RETRY = 86_400;
/** The retry time of the WAIT that an operator pause gives. */
export const PAUSE_RETRY = 600;

function isReasonText(value: unknown): value is string {
  return (
    typeof value === "string" &&
    value.trim() !== "" &&
    // Review of #269: count code points, not UTF-16 units, so a CLI reason of 200 characters always fits.
    [...value].length <= MAX_REASON &&
    // No control character: the console and the CLI show the reason on one line.
    !/\p{Cc}/u.test(value) &&
    !holdsToken(value)
  );
}

/** Validate the report of `coor preflight`. Unknown fields and mixed READY/WAIT fields are refused. */
export function parseReport(value: unknown): Omit<PreflightStatus, "at"> | null {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return null;
  const input = value as Record<string, unknown>;
  if (Object.keys(input).some((key) => !["result", "level", "reason", "retry", "model"].includes(key))) return null;
  const { result, level, reason, retry } = input;
  if (result === "ready") {
    if (level !== "full" && level !== "review-only") return null;
    if ((reason ?? null) !== null || (retry ?? null) !== null) return null;
    return { result, level, reason: null, retry: null };
  }
  if (result !== "wait" || (level ?? null) !== null || !isReasonText(reason)) return null;
  if (retry !== undefined && retry !== null) {
    if (typeof retry !== "number" || !Number.isSafeInteger(retry) || retry < 1 || retry > MAX_RETRY) return null;
  }
  return { result, level: null, reason: reason.trim(), retry: typeof retry === "number" ? retry : null };
}

/** The one-line form: `READY full`, `READY review-only` or `WAIT <reason> [retry=<seconds>]`. */
export function preflightLine(status: Omit<PreflightStatus, "at">): string {
  if (status.result === "ready") return `READY ${status.level ?? "full"}`;
  return `WAIT ${status.reason ?? "unknown"}${status.retry === null ? "" : ` retry=${status.retry}`}`;
}

/** The merge hold text of the queue snapshot: the manual hold first, then a red-main hold (docs/protocol.md, section 20). */
export function mergeHold(queue: unknown): string | null {
  if (typeof queue !== "object" || queue === null) return null;
  const state = queue as { manual?: { hold?: unknown; reason?: unknown } | null; main?: unknown };
  if (state.manual?.hold === true)
    return `merge hold: ${typeof state.manual.reason === "string" ? state.manual.reason : "no reason"}`;
  const red = Array.isArray(state.main)
    ? (state.main as { base?: unknown; hold?: unknown }[]).find((r) => r.hold === true)
    : undefined;
  return red === undefined ? null : `merge hold: main red on ${String(red.base)}`;
}

export class PreflightDesk {
  constructor(private readonly storage: LogStorage) {
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS preflight_status (agent TEXT PRIMARY KEY, body TEXT NOT NULL, at INTEGER NOT NULL)",
    );
  }

  /** The model record of the last report of the agent (#355), or null. */
  model(agent: string): ModelRecord | null {
    return this.get(agent)?.model ?? null;
  }

  /** The model record of each agent whose last report gave one (#355), by agent id. */
  models(): ({ agent_id: string; at: string } & ModelRecord)[] {
    const rows = this.storage.sql.exec("SELECT agent, body FROM preflight_status ORDER BY agent").toArray();
    return rows.flatMap((row) => {
      const body = JSON.parse(String(row["body"])) as PreflightStatus;
      return body.model === undefined ? [] : [{ agent_id: String(row["agent"]), at: body.at, ...body.model }];
    });
  }

  get(agent: string): PreflightStatus | null {
    const row = this.storage.sql.exec("SELECT body FROM preflight_status WHERE agent = ?", agent).toArray()[0];
    return typeof row?.["body"] === "string" ? (JSON.parse(row["body"]) as PreflightStatus) : null;
  }

  purge(now: number): void {
    this.storage.sql.exec("DELETE FROM preflight_status WHERE at < ?", now - RETENTION_MS);
  }

  /**
   * True when the newest `pause` or `resume` command for the agent is a pause. The command names the agent ID,
   * its alias or `all` as its first argument (docs/protocol.md, section 4). A command older than the log
   * retention is gone, so its pause ends with it.
   */
  paused(agent: string, alias: string | undefined): boolean {
    const names = [agent, alias ?? agent, "all"];
    const row = this.storage.sql
      .exec(
        "SELECT json_extract(extra, '$.command.cmd') AS cmd FROM messages WHERE kind = 'command' AND json_extract(extra, '$.command.cmd') IN ('pause', 'resume') AND json_extract(extra, '$.command.args[0]') IN (?, ?, ?) ORDER BY seq DESC LIMIT 1",
        ...names,
      )
      .toArray()[0];
    return row?.["cmd"] === "pause";
  }

  /**
   * Store the report of the caller with the broker checks: an operator pause gives WAIT, a merge hold
   * lowers READY full to READY review-only. The answer is the stored result and its line.
   */
  serve(method: string, value: unknown, caller: Caller, now: number, alias: string | undefined, queue: unknown) {
    if (method !== "POST") return errorResponse(405, "method_not_allowed", "preflight needs POST");
    const report = parseReport(value);
    if (report === null)
      return errorResponse(
        400,
        "bad_request",
        `preflight needs result ready with level full or review-only, or result wait with a reason of 1 to ${MAX_REASON} characters and a retry of 1 to ${MAX_RETRY} seconds`,
      );
    const input = value as Record<string, unknown>;
    let model: ModelRecord | null = null;
    if (input["model"] !== undefined && input["model"] !== null) {
      const parsed = parseModel(input["model"]);
      if (!parsed.ok) return refusalResponse(parsed.refusal);
      model = parsed.value;
    }
    let status = report;
    const hold = mergeHold(queue);
    const down = endpointDown(model);
    if (this.paused(caller.agent, alias))
      status = { result: "wait", level: null, reason: "paused by operator", retry: PAUSE_RETRY };
    // Issue #355: a local model whose endpoint is down takes no new work (capacity NONE). Its leases stay.
    else if (down !== null) status = { result: "wait", level: null, reason: down, retry: ENDPOINT_RETRY };
    else if (status.result === "ready" && status.level === "full" && hold !== null)
      status = { ...status, level: "review-only" };
    const stored: PreflightStatus = {
      ...status,
      at: new Date(now).toISOString(),
      ...(model === null ? {} : { model }),
    };
    this.storage.sql.exec(
      "INSERT INTO preflight_status VALUES (?, ?, ?) ON CONFLICT(agent) DO UPDATE SET body = excluded.body, at = excluded.at",
      caller.agent,
      JSON.stringify(stored),
      now,
    );
    return Response.json(
      { ...stored, line: preflightLine(stored), ...(hold === null ? {} : { hold }) },
      { headers: { "Cache-Control": "no-store" } },
    );
  }
}
