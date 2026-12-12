// The runner hosts of one channel (NeoTech/agent-swarm#304): enrol, approve, grant of a protected label, revoke; docs/decisions/304-runner-enrolment.md, sections 7 and 12 (D3, D6).
import { BROKER_AGENT, errorResponse } from "./protocol.js";
import { type RunnerContext, answer, labelText, numberOf, textOf } from "./runner_context.js";
import type { RunnerOp } from "./runner_rules.js";
import type { RunnerSettings, Sql } from "./runner_settings.js";
import { DAY_MS } from "./token_rules.js";

/** The hosts that wait for an approval, and all rows of the table. */
export const MAX_PENDING = 16;
const MAX_HOSTS = 256;
const PENDING_MS = 7 * DAY_MS;
/** New keys of one host in one hour. Each one writes an audit line, and a loop must not push out the older ones. */
const MAX_KEYS = 10;
const HOUR_MS = 60 * 60 * 1000;

type State = "pending" | "approved" | "revoked";
type Op<Name extends RunnerOp["op"]> = Extract<RunnerOp, { op: Name }>;

export interface RunnerHost {
  host: string;
  public_key: string;
  fingerprint: string;
  state: State;
  /** The approved labels that need no second approval. */
  labels: string[];
  /** The protected labels that an admin granted. A host has labels of one of the two kinds only. */
  protected_labels: string[];
  max: number | null;
  expires_ms: number | null;
  enrolled_ms: number;
  /** The times of the new keys in the last hour. */
  key_times: number[];
}

export function ensureHosts(sql: Sql): void {
  sql.exec(
    "CREATE TABLE IF NOT EXISTS runner_hosts (host TEXT PRIMARY KEY, public_key TEXT NOT NULL, fingerprint TEXT NOT NULL, state TEXT NOT NULL, labels TEXT NOT NULL, protected TEXT NOT NULL, max INTEGER, expires_ms INTEGER, enrolled_ms INTEGER NOT NULL, key_times TEXT NOT NULL)",
  );
}

function hostOf(row: Record<string, unknown>): RunnerHost {
  return {
    host: textOf(row, "host"),
    public_key: textOf(row, "public_key"),
    fingerprint: textOf(row, "fingerprint"),
    state: textOf(row, "state") as State,
    labels: JSON.parse(textOf(row, "labels")) as string[],
    protected_labels: JSON.parse(textOf(row, "protected")) as string[],
    max: row["max"] === null ? null : numberOf(row, "max"),
    expires_ms: row["expires_ms"] === null ? null : numberOf(row, "expires_ms"),
    enrolled_ms: numberOf(row, "enrolled_ms"),
    key_times: JSON.parse(textOf(row, "key_times")) as number[],
  };
}

export function readHost(sql: Sql, host: string): RunnerHost | null {
  const row = sql.exec("SELECT * FROM runner_hosts WHERE host = ?", host).toArray()[0];
  return row === undefined ? null : hostOf(row);
}

export function listHosts(sql: Sql): RunnerHost[] {
  return sql.exec("SELECT * FROM runner_hosts ORDER BY host").toArray().map(hostOf);
}

/** A host as each reader sees it. The fingerprint is public: a person compares it with the host. */
export function hostView(host: RunnerHost, now: number): object {
  const expired = host.state === "approved" && host.expires_ms !== null && host.expires_ms <= now;
  return {
    host: host.host,
    fingerprint: host.fingerprint,
    state: expired ? "expired" : host.state,
    labels: host.labels,
    protected_labels: host.protected_labels,
    max: host.max,
    expires_at: host.expires_ms === null ? null : new Date(host.expires_ms).toISOString(),
    enrolled_at: new Date(host.enrolled_ms).toISOString(),
  };
}

/** Why the host cannot have a runner with these labels now, or null. The settings of today decide, not those of the approval. */
export function grantRefusal(
  host: RunnerHost | null,
  labels: readonly string[],
  settings: RunnerSettings,
  now: number,
): Response | null {
  if (host === null || host.state !== "approved" || host.expires_ms === null || host.expires_ms <= now)
    return errorResponse(403, "host_not_approved", "this host has no valid approval in this channel: ask an admin");
  const open = host.labels.filter((l) => settings.labels.includes(l) && !settings.protected_labels.includes(l));
  const closed = host.protected_labels.filter((l) => settings.protected_labels.includes(l));
  const bad = labels.find((label) => !open.includes(label) && !closed.includes(label));
  if (bad !== undefined) return errorResponse(403, "label_not_granted", `this host has no grant for the label ${bad}`);
  if (open.length > 0 && closed.length > 0)
    return errorResponse(403, "label_mix", "a host with a protected label cannot have an unprotected label");
  return null;
}

function store(ctx: RunnerContext, host: RunnerHost): void {
  ctx.sql.exec(
    "INSERT OR REPLACE INTO runner_hosts (host, public_key, fingerprint, state, labels, protected, max, expires_ms, enrolled_ms, key_times) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    host.host,
    host.public_key,
    host.fingerprint,
    host.state,
    JSON.stringify(host.labels),
    JSON.stringify(host.protected_labels),
    host.max,
    host.expires_ms,
    host.enrolled_ms,
    JSON.stringify(host.key_times),
  );
}

/** Drop the hosts that waited too long for an approval. It runs before each operation. */
export function sweepHosts(ctx: RunnerContext): void {
  ctx.sql.exec("DELETE FROM runner_hosts WHERE state = 'pending' AND enrolled_ms < ?", ctx.now - PENDING_MS);
}

const brief = (host: RunnerHost): string => `host ${host.host} key ${host.fingerprint.slice(0, 16)}`;

/** Publish the key of the caller. A new key, a revoked host and a first call wait for an approval. */
export function enrol(ctx: RunnerContext, agent: string, op: Op<"enrol">): Response {
  const old = readHost(ctx.sql, agent);
  if (old !== null && old.public_key === op.public_key && old.state !== "revoked")
    return answer(hostView(old, ctx.now));
  const recent = (old?.key_times ?? []).filter((time) => time > ctx.now - HOUR_MS);
  if (recent.length >= MAX_KEYS)
    return errorResponse(429, "runner_rate", `a host can publish ${MAX_KEYS} keys in one hour`);
  const count = (where: string): number =>
    Number(ctx.sql.exec(`SELECT COUNT(*) AS n FROM runner_hosts WHERE ${where}`).toArray()[0]?.["n"]);
  if (old?.state !== "pending" && count("state = 'pending'") >= MAX_PENDING)
    return errorResponse(409, "host_limit", `${MAX_PENDING} hosts wait for an approval`);
  if (old === null && count("1 = 1") >= MAX_HOSTS) {
    const dropped = ctx.sql
      .exec("SELECT host FROM runner_hosts WHERE state = 'revoked' ORDER BY enrolled_ms LIMIT 1")
      .toArray()[0];
    if (dropped === undefined) return errorResponse(409, "host_limit", `the channel has ${MAX_HOSTS} runner hosts`);
    ctx.sql.exec("DELETE FROM runner_hosts WHERE host = ?", textOf(dropped, "host"));
  }
  const host: RunnerHost = {
    host: agent,
    public_key: op.public_key,
    fingerprint: op.fingerprint,
    state: "pending",
    labels: [],
    protected_labels: [],
    max: null,
    expires_ms: null,
    enrolled_ms: ctx.now,
    key_times: [...recent, ctx.now],
  };
  store(ctx, host);
  ctx.record("runner_enrol", brief(host), old === null ? "new host" : "the host must be approved again");
  return answer(hostView(host, ctx.now), 201);
}

/** Approve a host for unprotected labels. A second approval replaces the first one and each protected grant. */
export function approve(ctx: RunnerContext, op: Op<"approve">): Response {
  const host = readHost(ctx.sql, op.host);
  if (host === null || host.state === "revoked")
    return errorResponse(404, "not_found", "no host of this name waits in this channel: run coor runner enrol on it");
  // The admin compares the key with the host out of band. A changed key must not get the approval.
  if (host.fingerprint !== op.fingerprint)
    return errorResponse(409, "fingerprint", "the fingerprint is not the one of this host: read it on the host again");
  const settings = ctx.settings;
  const unknown = op.labels.find((label) => !settings.labels.includes(label));
  if (unknown !== undefined)
    return errorResponse(403, "label_not_allowed", `the channel does not allow the label ${unknown}`);
  const closed = op.labels.find((label) => settings.protected_labels.includes(label));
  if (closed !== undefined)
    return errorResponse(403, "label_protected", `the label ${closed} is protected: use coor runner grant`);
  const next: RunnerHost = {
    ...host,
    state: "approved",
    labels: op.labels,
    protected_labels: [],
    max: op.max,
    expires_ms: ctx.now + op.days * DAY_MS,
  };
  store(ctx, next);
  const until = new Date(ctx.now + op.days * DAY_MS).toISOString();
  ctx.record("runner_approve", `${brief(next)}: labels ${labelText(next.labels)} max ${next.max ?? "channel"}`, until);
  ctx.post(BROKER_AGENT, host.host, "runner", `runner host ${host.host} approved: labels ${labelText(next.labels)}`);
  return answer(hostView(next, ctx.now));
}

/** The second approval (D3): an admin adds one protected label to a host that has no unprotected label. */
export function grant(ctx: RunnerContext, op: Op<"grant">): Response {
  if (!ctx.isAdmin) return errorResponse(403, "forbidden", "only an admin can grant a protected label");
  const host = readHost(ctx.sql, op.host);
  if (host === null || host.state !== "approved" || (host.expires_ms ?? 0) <= ctx.now)
    return errorResponse(409, "host_not_approved", "approve the host first, with no label");
  if (!ctx.settings.protected_labels.includes(op.label))
    return errorResponse(403, "label_not_allowed", "this label is not a protected label of the channel");
  if (host.labels.length > 0)
    return errorResponse(409, "label_mix", "a host with a protected label cannot have an unprotected label");
  const next = { ...host, protected_labels: [...new Set([...host.protected_labels, op.label])].sort() };
  store(ctx, next);
  ctx.record("runner_grant", `${brief(next)}: protected label ${op.label}`);
  return answer(hostView(next, ctx.now));
}

/** Take the approval from a host. The caller ends its runners in the same transaction. Null: there is nothing to revoke. */
export function revokeHost(ctx: RunnerContext, name: string, why: string, ended: number): RunnerHost | null {
  const host = readHost(ctx.sql, name);
  if (host === null || host.state === "revoked") return null;
  const next: RunnerHost = { ...host, state: "revoked", labels: [], protected_labels: [], max: null, expires_ms: null };
  store(ctx, next);
  ctx.record("runner_revoke", `${brief(next)}: ${ended} runners ended`, why);
  ctx.post(BROKER_AGENT, name, "runner", `runner host ${name} revoked`);
  return next;
}
