// The runners of one channel and their sealed secrets (NeoTech/agent-swarm#304): request, store, pick-up, removal and expiry; docs/decisions/304-runner-enrolment.md, section 13.4 (conditions C1 to C4).
import { BROKER_AGENT, errorResponse } from "./protocol.js";
import { type RunnerContext, answer, labelText, numberOf, textOf } from "./runner_context.js";
import { grantRefusal, readHost } from "./runner_hosts.js";
import type { RunnerOp, SealedSecret } from "./runner_rules.js";
import type { Sql } from "./runner_settings.js";
import { DAY_MS } from "./token_rules.js";

/** The event that carries the wrapped unlock key to the host, and the event with an outcome for the creating agent. */
export const SECRET_EVENT = "runner_secret";
export const OUTCOME_EVENT = "runner";
/** An ended row stays this long for the list. GitHub removes an offline runner after the same time. */
const KEEP_MS = 14 * DAY_MS;
const HOUR_MS = 60 * 60 * 1000;
const MAX_LISTED = 200;

/**
 * `requested`: the host asked. `stored`: the broker has the cipher text.
 * `started`: the host has it. `ended`: no new job; `clean` is true when the
 * creating agent found that GitHub has no such runner.
 */
type State = "requested" | "stored" | "started" | "ended";
type Op<Name extends RunnerOp["op"]> = Extract<RunnerOp, { op: Name }>;

interface Runner {
  id: string;
  name: string;
  host: string;
  labels: string[];
  state: State;
  outcome: string | null;
  code: string | null;
  clean: boolean;
  runner_id: number | null;
  created_ms: number;
  changed_ms: number;
  /** The end of the time for the pick-up, by the clock of the broker. */
  expires_ms: number;
  secret: string | null;
}

/** A runner counts against the limits until the creating agent found it gone from GitHub. */
const COUNTED = "(state != 'ended' OR clean = 0)";

export function ensureRunners(sql: Sql): void {
  sql.exec(
    "CREATE TABLE IF NOT EXISTS runners (id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE, host TEXT NOT NULL, labels TEXT NOT NULL, state TEXT NOT NULL, outcome TEXT, code TEXT, clean INTEGER NOT NULL DEFAULT 0, seen INTEGER NOT NULL DEFAULT 0, runner_id INTEGER, created_ms INTEGER NOT NULL, changed_ms INTEGER NOT NULL, expires_ms INTEGER NOT NULL, secret TEXT, refused TEXT NOT NULL DEFAULT '[]')",
  );
}

function runnerOf(row: Record<string, unknown>): Runner {
  const text = (key: string): string | null => (row[key] === null ? null : textOf(row, key));
  return {
    id: textOf(row, "id"),
    name: textOf(row, "name"),
    host: textOf(row, "host"),
    labels: JSON.parse(textOf(row, "labels")) as string[],
    state: textOf(row, "state") as State,
    outcome: text("outcome"),
    code: text("code"),
    clean: numberOf(row, "clean") === 1,
    runner_id: row["runner_id"] === null ? null : numberOf(row, "runner_id"),
    created_ms: numberOf(row, "created_ms"),
    changed_ms: numberOf(row, "changed_ms"),
    expires_ms: numberOf(row, "expires_ms"),
    secret: text("secret"),
  };
}

function select(sql: Sql, where: string, ...values: (string | number)[]): Runner[] {
  return sql
    .exec(`SELECT * FROM runners WHERE ${where}`, ...values)
    .toArray()
    .map(runnerOf);
}

/** Random bytes of the Web Crypto generator in hex. */
export function randomHex(bytes: number): string {
  return Array.from(crypto.getRandomValues(new Uint8Array(bytes)), (byte) => byte.toString(16).padStart(2, "0")).join(
    "",
  );
}

const byId = (sql: Sql, id: string): Runner | null => select(sql, "id = ?", id)[0] ?? null;
const short = (runner: Runner): string => `object ${runner.id.slice(0, 8)}`;
const iso = (ms: number): string => new Date(ms).toISOString();

/** A runner as each reader sees it: the first characters of the id only, and never the secret. */
function view(runner: Runner): object {
  return {
    id: runner.id.slice(0, 8),
    name: runner.name,
    host: runner.host,
    labels: runner.labels,
    state: runner.state,
    outcome: runner.outcome,
    code: runner.code,
    clean: runner.clean,
    runner_id: runner.runner_id,
    created_at: iso(runner.created_ms),
    changed_at: iso(runner.changed_ms),
    expires_at: iso(runner.expires_ms),
  };
}

export function listRunners(sql: Sql): object[] {
  return select(sql, "1 = 1 ORDER BY (state = 'ended'), created_ms DESC LIMIT ?", MAX_LISTED).map(view);
}

/**
 * End a runner: the cipher text goes at once. GitHub can still have the runner
 * until `clean`. A request that the creating agent never saw is clean at once:
 * nobody made a runner for it.
 */
function end(ctx: RunnerContext, runner: Runner, outcome: string, code: string | null = null, clean = false): void {
  ctx.sql.exec(
    "UPDATE runners SET state = 'ended', outcome = ?, code = ?, clean = (? OR (state = 'requested' AND seen = 0)), changed_ms = ?, secret = NULL WHERE id = ?",
    outcome,
    code,
    clean ? 1 : 0,
    ctx.now,
    runner.id,
  );
}

function tellCreator(ctx: RunnerContext, runner: Runner, outcome: string): void {
  const creator = ctx.settings.creator;
  if (creator !== null) ctx.post(BROKER_AGENT, creator, OUTCOME_EVENT, `runner secret ${short(runner)}: ${outcome}`);
}

/** End each object whose time is over (C3). It runs before each operation and in the alarm, so a late alarm changes nothing. */
export function sweep(ctx: RunnerContext): void {
  for (const runner of select(ctx.sql, "state IN ('requested', 'stored') AND expires_ms <= ?", ctx.now)) {
    if (runner.state === "stored") {
      ctx.record(
        "runner_secret_expire",
        `${short(runner)} for ${runner.host}, not picked up`,
        runner.name,
        BROKER_AGENT,
      );
      tellCreator(ctx, runner, "expired, not picked up");
    }
    end(ctx, runner, "expired", runner.state === "stored" ? "not_picked_up" : "no_creator");
  }
  ctx.sql.exec("DELETE FROM runners WHERE state = 'ended' AND changed_ms < ?", ctx.now - KEEP_MS);
}

export function nextRunnerExpiry(sql: Sql): number | null {
  const row = sql.exec("SELECT MIN(expires_ms) AS at FROM runners WHERE state IN ('requested', 'stored')").toArray()[0];
  return typeof row?.["at"] === "number" ? row["at"] + 1 : null;
}

/** The host asks for one runner. The broker checks the approval, each label and each limit before the creating agent sees it. */
export function request(ctx: RunnerContext, agent: string, op: Op<"request">): Response {
  const settings = ctx.settings;
  if (settings.creator === null)
    return errorResponse(409, "runners_off", "runner enrolment is off: an admin runs coor runner config");
  const host = readHost(ctx.sql, agent);
  const refusal = grantRefusal(host, op.labels, settings, ctx.now);
  if (refusal !== null) return refusal;
  const count = (where: string, ...values: (string | number)[]): number =>
    Number(ctx.sql.exec(`SELECT COUNT(*) AS n FROM runners WHERE ${where}`, ...values).toArray()[0]?.["n"]);
  const most = Math.min(settings.max_per_host, host?.max ?? settings.max_per_host);
  if (count(`host = ? AND ${COUNTED}`, agent) >= most)
    return errorResponse(429, "runner_limit", `this host can have ${most} runners at one time`);
  if (count(COUNTED) >= settings.max_per_channel)
    return errorResponse(429, "runner_limit", `the channel can have ${settings.max_per_channel} runners at one time`);
  if (count("host = ? AND created_ms > ?", agent, ctx.now - HOUR_MS) >= settings.creates_per_hour)
    return errorResponse(429, "runner_rate", `this host can ask for ${settings.creates_per_hour} runners in one hour`);
  const id = randomHex(16);
  // GitHub permits 64 characters. The random part of the name is not the object id: the name is public.
  const name = `coor-${agent.slice(0, 40)}-${randomHex(4)}`;
  const expires = ctx.now + op.ttl_seconds * 1000;
  ctx.sql.exec(
    "INSERT INTO runners (id, name, host, labels, state, created_ms, changed_ms, expires_ms) VALUES (?, ?, ?, ?, 'requested', ?, ?, ?)",
    id,
    name,
    agent,
    JSON.stringify(op.labels),
    ctx.now,
    ctx.now,
    expires,
  );
  return answer({ id, name, labels: op.labels, expires_ms: expires, creator: settings.creator }, 201);
}

/** The state of one runner for its host or the creating agent. */
export function status(ctx: RunnerContext, agent: string, op: Op<"status">): Response {
  const runner = byId(ctx.sql, op.id);
  if (runner === null || (runner.host !== agent && ctx.settings.creator !== agent))
    return errorResponse(404, "not_found", "no such runner");
  return answer(view(runner));
}

/**
 * The creating agent stores the sealed secret of one request. In the same
 * transaction the broker makes the unlock message itself: one event to the
 * one host of the object, with the wrapped key in a fixed form. Thus no
 * client can send it to another agent or with a clear key (C1, C7).
 */
export function put(ctx: RunnerContext, agent: string, op: Op<"put">): Response {
  const runner = byId(ctx.sql, op.id);
  if (runner === null || runner.state !== "requested")
    return errorResponse(409, "runner_state", "this runner does not wait for a secret");
  const settings = ctx.settings;
  const refusal = grantRefusal(readHost(ctx.sql, runner.host), runner.labels, settings, ctx.now);
  if (refusal !== null) return refusal;
  if (runner.labels.some((label) => settings.protected_labels.includes(label)) && !ctx.isAdmin)
    return errorResponse(403, "label_protected", "a protected label needs a creating agent with the role admin");
  ctx.sql.exec(
    "UPDATE runners SET state = 'stored', runner_id = ?, secret = ?, changed_ms = ? WHERE id = ?",
    op.runner_id,
    JSON.stringify(op.secret),
    ctx.now,
    runner.id,
  );
  ctx.record(
    "runner_secret_store",
    `${short(runner)} for ${runner.host}: labels ${labelText(runner.labels)} expires ${iso(runner.expires_ms)}`,
    runner.name,
  );
  const { ephemeral_key, wrap_nonce, wrapped_key } = op.secret;
  ctx.post(agent, runner.host, SECRET_EVENT, `v1 ${runner.id} ${ephemeral_key} ${wrap_nonce} ${wrapped_key}`);
  return answer(view(runner), 201);
}

/** The host takes the cipher text one time (C2, C3). Another agent gets the answer of an unknown object, and an audit line. */
export function pickup(ctx: RunnerContext, agent: string, op: Op<"pickup">): Response {
  const missing = errorResponse(404, "not_found", "no such object");
  const runner = byId(ctx.sql, op.id);
  if (runner === null) return missing;
  if (runner.host !== agent) {
    const row = ctx.sql.exec("SELECT refused FROM runners WHERE id = ?", runner.id).toArray()[0] ?? {};
    const known = JSON.parse(textOf(row, "refused")) as string[];
    // One line for each agent and object: a loop of requests must not push older security entries out of the history.
    if (!known.includes(agent)) {
      ctx.sql.exec("UPDATE runners SET refused = ? WHERE id = ?", JSON.stringify([...known, agent]), runner.id);
      ctx.record("runner_secret_refused", `${short(runner)} asked by ${agent}`, runner.name);
    }
    return missing;
  }
  if (runner.state !== "stored" || runner.secret === null) return missing;
  const refusal = grantRefusal(readHost(ctx.sql, agent), runner.labels, ctx.settings, ctx.now);
  if (refusal !== null) return refusal;
  const { sender_key, nonce, ciphertext } = JSON.parse(runner.secret) as SealedSecret;
  ctx.sql.exec("UPDATE runners SET state = 'started', secret = NULL, changed_ms = ? WHERE id = ?", ctx.now, runner.id);
  ctx.record("runner_secret_pickup", `${short(runner)} by ${agent}`, runner.name);
  tellCreator(ctx, runner, "picked up");
  return answer({
    id: runner.id,
    name: runner.name,
    labels: runner.labels,
    expires_ms: runner.expires_ms,
    sender_key,
    nonce,
    ciphertext,
  });
}

/** The host says that its runner process ended, or that it did not start it. */
export function finish(ctx: RunnerContext, agent: string, op: Op<"finish">): Response {
  const runner = byId(ctx.sql, op.id);
  if (runner === null || runner.host !== agent) return errorResponse(404, "not_found", "no such runner");
  if (runner.state !== "ended") {
    end(ctx, runner, op.outcome);
    ctx.record("runner_gone", `runner ${runner.name} of host ${agent}`, op.outcome);
  }
  return answer({ name: runner.name, state: "ended" });
}

/** End a runner before its job. A secret that waits for the pick-up gets its audit line. */
function cancel(ctx: RunnerContext, runner: Runner, outcome: string): void {
  end(ctx, runner, outcome);
  if (runner.state === "stored") ctx.record("runner_secret_cancel", `${short(runner)} by ${ctx.who}`, runner.name);
}

/** Remove a runner: its host, or an admin of the channel. The creating agent then deletes it on GitHub. */
export function remove(ctx: RunnerContext, agent: string, admin: boolean, op: Op<"remove">): Response {
  const runner = select(ctx.sql, "name = ?", op.name)[0];
  if (runner === undefined) return errorResponse(404, "not_found", "this service made no runner of this name");
  if (runner.host !== agent && !admin) return errorResponse(403, "not_owner", "a host can remove its own runners only");
  if (runner.state !== "ended") {
    cancel(ctx, runner, "removed");
    ctx.record("runner_remove", `runner ${runner.name} of host ${runner.host}`);
  }
  return answer(view(select(ctx.sql, "name = ?", op.name)[0] ?? runner));
}

/** End each runner of a host (revoke). Returns the count. */
export function endAll(ctx: RunnerContext, host: string): number {
  const live = select(ctx.sql, "host = ? AND state != 'ended'", host);
  for (const runner of live) cancel(ctx, runner, "revoked");
  return live.length;
}

/** End each runner of the channel: the service was turned off. */
export function endChannel(ctx: RunnerContext): void {
  for (const runner of select(ctx.sql, "state != 'ended'")) cancel(ctx, runner, "turned_off");
}

/** True while GitHub can have a runner of this service. */
export const hasRunners = (sql: Sql): boolean => select(sql, `${COUNTED} LIMIT 1`).length > 0;

/** What the creating agent must do: make a config for `requests`, delete `ended` on GitHub, and look for `started`. */
export function runnerWork(ctx: RunnerContext): object {
  const brief = (runner: Runner): object => ({
    id: runner.id,
    name: runner.name,
    host: runner.host,
    labels: runner.labels,
    runner_id: runner.runner_id,
    changed_ms: runner.changed_ms,
  });
  // From now on the creating agent can make the runner on GitHub.
  ctx.sql.exec("UPDATE runners SET seen = 1 WHERE state = 'requested' AND seen = 0");
  return {
    requests: select(ctx.sql, "state = 'requested' ORDER BY created_ms").map((runner) => ({
      ...brief(runner),
      expires_ms: runner.expires_ms,
      public_key: readHost(ctx.sql, runner.host)?.public_key ?? "",
    })),
    started: select(ctx.sql, "state = 'started' ORDER BY created_ms").map(brief),
    ended: select(ctx.sql, "state = 'ended' AND clean = 0 ORDER BY changed_ms LIMIT 100").map(brief),
  };
}

/** The creating agent reports: it could not make the runner, GitHub has no such runner, or the runner is lost. */
export function settle(ctx: RunnerContext, op: Op<"settle">): Response {
  const runner = byId(ctx.sql, op.id);
  if (runner === null) return errorResponse(404, "not_found", "no such runner");
  if (runner.state === "ended") {
    if (op.clean && !runner.clean)
      ctx.sql.exec("UPDATE runners SET clean = 1, changed_ms = ? WHERE id = ?", ctx.now, runner.id);
  } else {
    end(ctx, runner, op.outcome, op.code, op.clean);
    if (runner.state === "stored") ctx.record("runner_secret_cancel", `${short(runner)} by ${ctx.who}`, op.code);
    else ctx.record("runner_gone", `runner ${runner.name} of host ${runner.host}`, `${op.outcome}: ${op.code}`);
  }
  return answer({ name: runner.name, state: "ended" });
}
