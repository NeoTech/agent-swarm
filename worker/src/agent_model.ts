// The model record and the per-model tally of local model agents (NeoTech/agent-swarm#355); RFC 3986 host and port syntax, Cloudflare Durable Objects SQLite docs.
import type { LogStorage } from "./log.js";
import { type Result, errorResponse, refuse } from "./protocol.js";
import { holdsToken } from "./token_rules.js";

export const MODEL_CLASSES = ["hosted", "local"] as const;
export type ModelClass = (typeof MODEL_CLASSES)[number];
/** The reasons of a failed endpoint check (docs/protocol.md, section 28). */
export const ENDPOINT_REASONS = [
  "port closed",
  "not an OpenAI endpoint",
  "model not served",
  "timeout",
  "host not found",
  "key refused",
] as const;
export type EndpointReason = (typeof ENDPOINT_REASONS)[number];
/** The tally events. `task` also counts by itself at each new lease. */
export const MODEL_EVENTS = ["task", "pr", "finding", "rework", "contradicted"] as const;
export type ModelEvent = (typeof MODEL_EVENTS)[number];
/** The most tally rows in one channel; a new row after this is refused. */
export const MAX_TALLY_ROWS = 1024;
/** The largest count of one tally record. */
export const MAX_TALLY_COUNT = 100;
/** The retry of the WAIT that a down endpoint gives. */
export const ENDPOINT_RETRY = 60;

/**
 * The model of one agent, as `coor preflight` reports it. A local agent also gives its endpoint and the result of
 * the endpoint check. The model class gives no role and takes none away: no lease or queue reads it.
 */
export interface ModelRecord {
  class: ModelClass;
  id: string;
  endpoint: string | null;
  endpoint_state: "up" | "down" | null;
  endpoint_reason: EndpointReason | null;
}

const MODEL_KEYS = new Set(["class", "id", "endpoint", "endpoint_state", "endpoint_reason"]);
const MODEL_ID = /^[A-Za-z0-9][A-Za-z0-9._:/+-]{0,127}$/;
const ROLE = /^[a-z][a-z0-9-]{0,31}$/;
const HOST_NAME =
  /^(?=.{1,253}$)[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?(?:\.[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?)*$/;
const IPV6 = /^\[[0-9A-Fa-f:.]{2,45}\]$/;

const BAD = (message: string): Result<never> => refuse(400, "bad_request", message);

/**
 * Check an endpoint: `host:port` only. A URL with credentials (`user:secret@host`) is refused, so that a secret
 * never goes into the broker store. The answer is the endpoint text, or the reason of the refusal.
 */
export function parseEndpoint(value: unknown): Result<string> {
  if (typeof value !== "string" || value === "" || value.length > 300)
    return BAD("the endpoint must be host:port, at most 300 characters");
  if (value.includes("@") || holdsToken(value))
    return BAD("the endpoint holds credentials: give host:port only, never a user, a password or a token");
  if (value.includes("/") || value.includes("?") || value.includes("#"))
    return BAD("the endpoint must be host:port, with no scheme, path or query");
  const split = value.lastIndexOf(":");
  const host = value.slice(0, split);
  const port = value.slice(split + 1);
  const portNumber = /^[0-9]{1,5}$/.test(port) ? Number(port) : NaN;
  if (split < 1 || !(portNumber >= 1 && portNumber <= 65535)) return BAD("the endpoint needs a port from 1 to 65535");
  if (!HOST_NAME.test(host) && !IPV6.test(host)) return BAD("the endpoint host must be a host name, IPv4 or [IPv6]");
  return { ok: true, value };
}

/** Check the `model` field of a preflight report. */
export function parseModel(value: unknown): Result<ModelRecord> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return BAD("the model must be an object");
  const input = value as Record<string, unknown>;
  if (Object.keys(input).some((key) => !MODEL_KEYS.has(key)))
    return BAD("the model takes class, id, endpoint, endpoint_state and endpoint_reason only");
  const modelClass = MODEL_CLASSES.find((known) => known === input["class"]);
  if (modelClass === undefined) return BAD('the model class must be "hosted" or "local"');
  const id = input["id"];
  if (typeof id !== "string" || !MODEL_ID.test(id) || holdsToken(id))
    return BAD("the model id must be 1 to 128 characters: letters, digits and . _ : / + -");
  if (modelClass === "hosted") {
    if (["endpoint", "endpoint_state", "endpoint_reason"].some((key) => (input[key] ?? null) !== null))
      return BAD("a hosted model has no endpoint");
    return { ok: true, value: { class: modelClass, id, endpoint: null, endpoint_state: null, endpoint_reason: null } };
  }
  const endpoint = parseEndpoint(input["endpoint"]);
  if (!endpoint.ok) return endpoint;
  const state = input["endpoint_state"];
  if (state !== "up" && state !== "down") return BAD('a local model needs endpoint_state "up" or "down"');
  const reason = input["endpoint_reason"] ?? null;
  if (state === "up" && reason !== null) return BAD("an endpoint that is up has no endpoint_reason");
  const known = ENDPOINT_REASONS.find((r) => r === reason);
  if (state === "down" && known === undefined)
    return BAD(`endpoint_reason must be one of: ${ENDPOINT_REASONS.join(", ")}`);
  return {
    ok: true,
    value: { class: modelClass, id, endpoint: endpoint.value, endpoint_state: state, endpoint_reason: known ?? null },
  };
}

/** The WAIT reason of a down endpoint: `endpoint down: <host:port> <reason>`. Null when the model can take work. */
export function endpointDown(model: ModelRecord | null): string | null {
  if (model === null || model.endpoint_state !== "down") return null;
  return `endpoint down: ${model.endpoint ?? "?"} ${model.endpoint_reason ?? "timeout"}`;
}

/** A tally record of an agent: one event for its model and a role. */
export interface TallyInput {
  event: ModelEvent;
  role: string;
  count: number;
}

export function parseTally(value: unknown): Result<TallyInput> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return BAD("the record must be an object");
  const input = value as Record<string, unknown>;
  if (Object.keys(input).some((key) => !["event", "role", "count"].includes(key)))
    return BAD("the record takes event, role and count only");
  const event = MODEL_EVENTS.find((known) => known === input["event"]);
  if (event === undefined) return BAD(`event must be one of: ${MODEL_EVENTS.join(", ")}`);
  const role = input["role"];
  if (typeof role !== "string" || !ROLE.test(role))
    return BAD("role must be 1 to 32 characters: a lowercase letter, then lowercase letters, digits or -");
  const count = input["count"] ?? 1;
  if (typeof count !== "number" || !Number.isSafeInteger(count) || count < 1 || count > MAX_TALLY_COUNT)
    return BAD(`count must be a whole number from 1 to ${MAX_TALLY_COUNT}`);
  return { ok: true, value: { event, role, count } };
}

/** One row of the summary: the counts of one model id in one role. */
export interface TallyRow {
  model_id: string;
  model_class: ModelClass;
  role: string;
  task: number;
  pr: number;
  finding: number;
  rework: number;
  contradicted: number;
}

/** The per-model, per-role counts of one channel. coor does not route by them: they are for the owner. */
export class ModelTally {
  constructor(private readonly storage: LogStorage) {
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS model_tally (model_id TEXT NOT NULL, model_class TEXT NOT NULL, role TEXT NOT NULL, event TEXT NOT NULL, count INTEGER NOT NULL, PRIMARY KEY (model_id, model_class, role, event))",
    );
  }

  /** Add `count` to one row. False when the table is full and the row is new. */
  add(model: ModelRecord, role: string, event: ModelEvent, count: number): boolean {
    const sql = this.storage.sql;
    const key = [model.id, model.class, role, event];
    const old = sql
      .exec("SELECT count FROM model_tally WHERE model_id = ? AND model_class = ? AND role = ? AND event = ?", ...key)
      .toArray()[0];
    if (old === undefined) {
      const rows = Number(sql.exec("SELECT COUNT(*) AS n FROM model_tally").toArray()[0]?.["n"] ?? 0);
      if (rows >= MAX_TALLY_ROWS) return false;
      sql.exec("INSERT INTO model_tally VALUES (?, ?, ?, ?, ?)", ...key, count);
    } else
      sql.exec(
        "UPDATE model_tally SET count = count + ? WHERE model_id = ? AND model_class = ? AND role = ? AND event = ?",
        count,
        ...key,
      );
    return true;
  }

  /** Count a new lease as a task of the lease kind. An agent with no model record is not counted. */
  taken(model: ModelRecord | null, kind: unknown): void {
    if (model === null || typeof kind !== "string" || !ROLE.test(kind)) return;
    if (!this.add(model, kind, "task", 1)) console.log("coor: model tally full: a task is not counted");
  }

  /** The `POST .../model` route: the caller adds an event for its own model. */
  record(model: ModelRecord | null, value: unknown): Response {
    const input = parseTally(value);
    if (!input.ok) return errorResponse(input.refusal.status, input.refusal.code, input.refusal.message);
    if (model === null)
      return errorResponse(409, "no_model", "the agent has no model record: run coor preflight with a [model] table");
    if (!this.add(model, input.value.role, input.value.event, input.value.count))
      return errorResponse(413, "too_large", `the channel has ${MAX_TALLY_ROWS} tally rows`);
    return Response.json({ recorded: input.value, model: { class: model.class, id: model.id } });
  }

  /** Each row, sorted by model id and role. */
  rows(): TallyRow[] {
    const rows = new Map<string, TallyRow>();
    for (const row of this.storage.sql
      .exec("SELECT * FROM model_tally ORDER BY model_id, model_class, role")
      .toArray()) {
      const modelClass = row["model_class"] === "local" ? "local" : "hosted";
      const id = String(row["model_id"]);
      const role = String(row["role"]);
      const key = JSON.stringify([id, modelClass, role]);
      const entry = rows.get(key) ?? {
        model_id: id,
        model_class: modelClass,
        role,
        task: 0,
        pr: 0,
        finding: 0,
        rework: 0,
        contradicted: 0,
      };
      const event = MODEL_EVENTS.find((known) => known === row["event"]);
      if (event !== undefined) entry[event] += Number(row["count"]);
      rows.set(key, entry);
    }
    return [...rows.values()];
  }
}
