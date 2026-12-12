// The labels of existing runners (NeoTech/agent-swarm#304, requirement of 2026-12-09): the broker checks and audits a label change, and the creating agent does it on GitHub; docs/decisions/304-runner-enrolment.md, section 13.12.
import { errorResponse } from "./protocol.js";
import { type RunnerContext, answer, labelText, numberOf, textOf } from "./runner_context.js";
import { randomHex } from "./runner_desk.js";
import type { InventoryRunner, LabelChange, RunnerOp } from "./runner_rules.js";
import type { Sql } from "./runner_settings.js";
import { DAY_MS } from "./token_rules.js";

type Op<Name extends RunnerOp["op"]> = Extract<RunnerOp, { op: Name }>;

/** A change that the creating agent did not do in this time fails. An old order must not change a runner later. */
export const CHANGE_TTL_MS = 15 * 60 * 1000;
const MAX_QUEUED = 32;
const KEEP_MS = 7 * DAY_MS;

export function ensureLabels(sql: Sql): void {
  sql.exec(
    "CREATE TABLE IF NOT EXISTS runner_label_changes (id TEXT PRIMARY KEY, runner TEXT NOT NULL, change TEXT NOT NULL, labels TEXT NOT NULL, who TEXT NOT NULL, admin INTEGER NOT NULL, state TEXT NOT NULL, old TEXT, new TEXT, code TEXT, created_ms INTEGER NOT NULL)",
  );
  sql.exec(
    "CREATE TABLE IF NOT EXISTS runner_inventory (id INTEGER PRIMARY KEY, value TEXT NOT NULL, at_ms INTEGER NOT NULL)",
  );
}

interface Change {
  id: string;
  runner: string;
  change: LabelChange;
  labels: string[];
  who: string;
  admin: boolean;
  state: "queued" | "planned" | "done" | "failed";
  old: string[] | null;
  new: string[] | null;
  code: string | null;
  created_ms: number;
}

function changeOf(row: Record<string, unknown>): Change {
  const list = (key: string): string[] | null =>
    row[key] === null ? null : (JSON.parse(textOf(row, key)) as string[]);
  return {
    id: textOf(row, "id"),
    runner: textOf(row, "runner"),
    change: textOf(row, "change") as LabelChange,
    labels: list("labels") ?? [],
    who: textOf(row, "who"),
    admin: numberOf(row, "admin") === 1,
    state: textOf(row, "state") as Change["state"],
    old: list("old"),
    new: list("new"),
    code: row["code"] === null ? null : textOf(row, "code"),
    created_ms: numberOf(row, "created_ms"),
  };
}

const read = (sql: Sql, id: string): Change | null => {
  const row = sql.exec("SELECT * FROM runner_label_changes WHERE id = ?", id).toArray()[0];
  return row === undefined ? null : changeOf(row);
};

const view = ({ id, runner, state, old, new: next, code }: Change): object => ({
  id,
  runner,
  state,
  old,
  new: next,
  code,
});

function fail(ctx: RunnerContext, change: Change, code: string): void {
  ctx.sql.exec("UPDATE runner_label_changes SET state = 'failed', code = ? WHERE id = ?", code, change.id);
  // Before the plan the old labels are not known. The line then names the order.
  const what =
    change.old === null
      ? `${change.change} ${labelText(change.labels)}`
      : `${labelText(change.old)} -> ${labelText(change.new ?? [])}`;
  ctx.record("runner_labels", `runner ${change.runner}: ${what}`, `failed: ${code}`, change.who);
}

/** End the old orders. It runs before each operation. */
export function sweepChanges(ctx: RunnerContext): void {
  const late = ctx.sql
    .exec(
      "SELECT * FROM runner_label_changes WHERE state IN ('queued', 'planned') AND created_ms <= ?",
      ctx.now - CHANGE_TTL_MS,
    )
    .toArray();
  // A planned change can be done on GitHub with a lost report: the code says that nobody knows.
  for (const change of late.map(changeOf)) fail(ctx, change, change.state === "planned" ? "unknown" : "no_creator");
  ctx.sql.exec("DELETE FROM runner_label_changes WHERE created_ms < ?", ctx.now - KEEP_MS);
}

/** Why the caller cannot make this change, or null. Each changed label is in `labels`; a protected label needs an admin. */
function refusal(ctx: RunnerContext, changed: string[], present: string[], admin: boolean): Response | null {
  const { labels, protected_labels: closed } = ctx.settings;
  const unknown = changed.find((label) => !labels.includes(label));
  if (unknown !== undefined)
    return errorResponse(403, "label_not_allowed", `the channel does not allow the label ${unknown}`);
  // A new label on a runner with a protected label also sends other jobs to it, so each change of it needs an admin.
  const guarded = [...changed, ...present].find((label) => closed.includes(label));
  if (guarded !== undefined && !admin)
    return errorResponse(403, "label_protected", `the label ${guarded} is protected: the change needs the role admin`);
  return null;
}

/** An admin or a channel-admin orders a change. The creating agent does it. */
export function orderLabels(ctx: RunnerContext, op: Op<"labels">): Response {
  if (ctx.settings.creator === null)
    return errorResponse(409, "runners_off", "runner enrolment is off: an admin runs coor runner config");
  const refused = refusal(ctx, op.labels, [], ctx.isAdmin);
  if (refused !== null) return refused;
  const open = ctx.sql
    .exec("SELECT COUNT(*) AS n FROM runner_label_changes WHERE state IN ('queued', 'planned')")
    .toArray()[0];
  if (Number(open?.["n"]) >= MAX_QUEUED)
    return errorResponse(429, "runner_limit", `${MAX_QUEUED} label changes wait for the creating agent`);
  const id = randomHex(16);
  ctx.sql.exec(
    "INSERT INTO runner_label_changes (id, runner, change, labels, who, admin, state, created_ms) VALUES (?, ?, ?, ?, ?, ?, 'queued', ?)",
    id,
    op.runner,
    op.change,
    JSON.stringify(op.labels),
    ctx.who,
    ctx.isAdmin ? 1 : 0,
    ctx.now,
  );
  return answer({ id, runner: op.runner, state: "queued" }, 201);
}

export function changeStatus(ctx: RunnerContext, op: Op<"label_status">): Response {
  const change = read(ctx.sql, op.id);
  return change === null ? errorResponse(404, "not_found", "no such label change") : answer(view(change));
}

/** The orders for the creating agent. A planned one is here too: the answer to its plan can be lost. */
export function queuedChanges(sql: Sql): object[] {
  return sql
    .exec("SELECT * FROM runner_label_changes WHERE state IN ('queued', 'planned') ORDER BY created_ms")
    .toArray()
    .map(changeOf)
    .map(({ id, runner, change, labels }) => ({ id, runner, change, labels }));
}

/** The labels after the order, in lower case: GitHub compares labels without case. */
function expected(change: Change, old: string[]): string[] {
  if (change.change === "set") return change.labels;
  if (change.change === "remove") return old.filter((label) => !change.labels.includes(label));
  return [...old, ...change.labels];
}

const lower = (labels: readonly string[]): string[] => [...new Set(labels.map((label) => label.toLowerCase()))].sort();

/**
 * The creating agent read the labels of the runner and shows its plan. The
 * broker checks the order again with the true labels and writes the audit
 * line before GitHub changes: no change is without its line.
 */
export function planLabels(ctx: RunnerContext, op: Op<"label_plan">): Response {
  const change = read(ctx.sql, op.id);
  if (change === null || (change.state !== "queued" && change.state !== "planned"))
    return errorResponse(409, "runner_state", "this label change does not wait");
  const old = lower(op.old);
  const next = lower(op.new);
  if (change.state === "planned") {
    // The same plan again, or GitHub has the new labels already. The audit line is there.
    const same = next.join() === change.new?.join() && [change.old?.join(), change.new.join()].includes(old.join());
    return same ? answer(view(change)) : errorResponse(409, "runner_plan", "this label change has another plan");
  }
  if (next.join() !== lower(expected(change, old)).join())
    return errorResponse(409, "runner_plan", "the plan is not the ordered change");
  const changed = [...old.filter((label) => !next.includes(label)), ...next.filter((label) => !old.includes(label))];
  ctx.sql.exec(
    "UPDATE runner_label_changes SET old = ?, new = ? WHERE id = ?",
    JSON.stringify(old),
    JSON.stringify(next),
    change.id,
  );
  const planned: Change = { ...change, old, new: next };
  const refused = refusal(ctx, changed, old, change.admin);
  if (refused !== null) {
    const protectedLabel = changed.every((label) => ctx.settings.labels.includes(label));
    fail(ctx, planned, protectedLabel ? "label_protected" : "label_not_allowed");
    return refused;
  }
  ctx.sql.exec("UPDATE runner_label_changes SET state = 'planned' WHERE id = ?", change.id);
  ctx.record(
    "runner_labels",
    `runner ${change.runner}: ${labelText(old)} -> ${labelText(next)}`,
    `${change.change} ${labelText(change.labels)}`,
    change.who,
  );
  return answer(view({ ...planned, state: "planned" }));
}

export function doneLabels(ctx: RunnerContext, op: Op<"label_done">): Response {
  const change = read(ctx.sql, op.id);
  if (change === null || (change.state !== "planned" && (op.ok || change.state !== "queued")))
    return errorResponse(409, "runner_state", "this label change does not wait");
  if (op.ok) ctx.sql.exec("UPDATE runner_label_changes SET state = 'done' WHERE id = ?", change.id);
  else fail(ctx, change, op.code);
  return answer({ id: change.id, state: op.ok ? "done" : "failed" });
}

/** The runners of the repository as the creating agent last read them from GitHub. */
export function storeInventory(ctx: RunnerContext, runners: InventoryRunner[]): Response {
  ctx.sql.exec("INSERT OR REPLACE INTO runner_inventory VALUES (1, ?, ?)", JSON.stringify(runners), ctx.now);
  return answer({ stored: runners.length });
}

export function readInventory(sql: Sql): { at: string | null; runners: InventoryRunner[] } {
  const row = sql.exec("SELECT value, at_ms FROM runner_inventory WHERE id = 1").toArray()[0];
  if (row === undefined) return { at: null, runners: [] };
  return {
    at: new Date(numberOf(row, "at_ms")).toISOString(),
    runners: JSON.parse(textOf(row, "value")) as InventoryRunner[],
  };
}
