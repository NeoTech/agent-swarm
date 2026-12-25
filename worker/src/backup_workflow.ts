// The queue state part of a format 2 channel snapshot (NeoTech/agent-swarm#214, finding 5): export, strict validation and restore of the `workflow_state` row of worker/src/workflow_desk.ts; Cloudflare Durable Objects SQLite API.

import { isBranch } from "./lease_rules.js";
import type { LogStorage } from "./log.js";
import { MAX_COUNTER } from "./log_limits.js";
import { repairSerials } from "./queue_serials.js";
import type { State } from "./workflow_state.js";
import { holdsToken, isReason } from "./token_rules.js";
import { isAgentId, isWellFormed } from "./validate.js";
import { MAX_AFTER } from "./workflow_rules.js";
import { MAX_MAIN_BASES } from "./main_result.js";
import { MAX_REVIEWS, VERDICTS, type Verdict } from "./review_record.js";
import { TRAIN_RULES, checkTrainBook, checkTrainRules } from "./backup_train.js";
import {
  MAX_ENTRIES,
  QUEUE_MAX_CAP,
  QUEUE_TTL_MS,
  type QueueEntry,
  RESERVE_MS,
  hardLimitMs,
  isQueueMax,
  queueRefusal,
  reviewHeld,
} from "./queue_invariants.js";

type Json = Record<string, unknown>;

const ENTRY_REQUIRED = ["id", "kind", "key", "pr", "head", "base", "host", "agent", "state", "priority"];
const ENTRY_OPTIONAL = [
  "conflicting",
  "refresh_ordered_at",
  "refresh_fallback_at",
  "refresh_acked",
  "branch",
  "after",
  "left_unmerged",
  "override",
  "lease_id",
  "reserved_until",
  "enqueued_at",
  "taken_at",
  "hard_limit",
  "expires_at",
  // The merge train (#349): the train id of a member, and the solo flag.
  "train",
  "solo",
];
const RULES = ["review_limit", "host_limit", "agent_limit"];
const MAIN_FIELDS = ["base", "result", "head", "run", "hold", "at", "by"];
/** The entry limits of #334: stored only when an admin sets them. */
const QUEUE_MAX_RULES = ["review_queue_max", "merge_queue_max"];
/** The rule of #185 (stored only when on, so its only valid value is true) and the entry limits of #334. */
const RULE_OPTIONAL = ["require_clean_review", "refresh_order", "bisect_red_main", ...QUEUE_MAX_RULES, ...TRAIN_RULES];
const REVIEW_FIELDS = ["pr", "head", "base", "verdict", "agent", "at"];

/** The queue state of a fresh channel: the default of WorkflowDesk. */
export function emptyWorkflow(): Json {
  return { entries: [], serial: 0, rules: { review_limit: 2, host_limit: 1, agent_limit: 32 }, manual: null };
}

function bad(): never {
  throw new Error("invalid channel backup");
}
function object(value: unknown): Json {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return bad();
  return value as Json;
}
function whole(value: unknown): number {
  if (typeof value !== "number" || !Number.isSafeInteger(value) || value < 0) return bad();
  return value;
}
function text(value: unknown): string {
  if (typeof value !== "string" || !isWellFormed(value) || holdsToken(value)) return bad();
  return value;
}
function exact(row: Json, required: string[], optional: string[] = []): void {
  const keys = Object.keys(row);
  if (!required.every((k) => Object.hasOwn(row, k)) || keys.some((k) => !required.includes(k) && !optional.includes(k)))
    bad();
}
function pr(value: unknown): number {
  const n = whole(value);
  if (n < 1 || n > 9_999_999_999) return bad();
  return n;
}
function prs(value: unknown, min: number): number[] {
  if (!Array.isArray(value) || value.length < min || value.length > MAX_AFTER) return bad();
  const list = value.map(pr);
  if (new Set(list).size !== list.length) return bad();
  return list;
}

/** Copy only the known fields of the stored state, with the normalization of WorkflowDesk.read. */
function canonical(stored: Json): Json {
  const state = repairSerials({ ...emptyWorkflow(), ...stored } as unknown as State) as unknown as Json;
  const manual = state["manual"] as Json | null;
  const main = Array.isArray(state["main"]) ? (state["main"] as Json[]) : [];
  const entries = Array.isArray(state["entries"]) ? (state["entries"] as Json[]) : [];
  const reviews = Array.isArray(state["reviews"]) ? (state["reviews"] as Json[]) : [];
  return {
    // The review results of #185 appear only when the channel has one: an old snapshot reader sees no new field.
    ...(reviews.length === 0
      ? {}
      : { reviews: reviews.map((r) => Object.fromEntries(REVIEW_FIELDS.map((key) => [key, r[key]]))) }),
    entries: entries.map((entry) => {
      const copy: Json = {};
      for (const key of [...ENTRY_REQUIRED, ...ENTRY_OPTIONAL]) if (entry[key] !== undefined) copy[key] = entry[key];
      copy["priority"] = entry["override"] ?? "normal";
      return copy;
    }),
    serial: state["serial"],
    rules: state["rules"],
    manual: manual === null || manual["hold"] !== true ? null : { hold: true, reason: manual["reason"] },
    // The post-merge results (#190). No result: no field, so an older broker still restores the snapshot.
    ...(main.length === 0
      ? {}
      : { main: main.map((r) => Object.fromEntries(MAIN_FIELDS.map((key) => [key, r[key]]))) }),
    // The merge trains (#349): only on a channel that formed one, so a classic snapshot has no new field.
    ...(state["train"] === undefined ? {} : { train: state["train"] }),
  };
}

function hasTable(storage: LogStorage): boolean {
  return (
    storage.sql.exec("SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'workflow_state'").toArray()
      .length > 0
  );
}

/** The queue state of the channel for a snapshot: merge hold, rules, entries, `--after` and active leases. */
export function exportWorkflow(storage: LogStorage): Json {
  if (!hasTable(storage)) return emptyWorkflow();
  const row = storage.sql.exec("SELECT body FROM workflow_state WHERE id = 1").toArray()[0];
  return row === undefined ? emptyWorkflow() : canonical(object(JSON.parse(String(row["body"])) as unknown));
}

/**
 * `exported` is the export time of the snapshot, by the source broker clock that wrote each entry time. It is at
 * most 5 minutes after the target time (backup.ts validate). Liveness uses backup.ts referenceTime (#224).
 */
function entry(value: unknown, exported: number): Json {
  const e = object(value);
  exact(e, ENTRY_REQUIRED, ENTRY_OPTIONAL);
  for (const v of Object.values(e)) if (typeof v === "string") text(v);
  if (whole(e["id"]) < 1) return bad();
  const kind = e["kind"];
  if (kind !== "review" && kind !== "merge") return bad();
  const number = pr(e["pr"]);
  if (!isBranch(e["base"]) || (e["branch"] !== undefined && !isBranch(e["branch"]))) return bad();
  if (e["key"] !== (kind === "review" ? `review:${number}` : `merge:${String(e["base"])}`)) return bad();
  if (!/^[a-f0-9]{40}$/.test(text(e["head"]))) return bad();
  const host = text(e["host"]);
  if ((host !== "" || kind === "review") && !/^[A-Za-z0-9_-]{1,64}$/.test(host)) return bad();
  // Only a token with the action `lease` enqueues or takes (workflow_service.ts), so the agent is an agent id.
  if (!isAgentId(text(e["agent"]))) return bad();
  const priorities = ["normal", "fix-hold"];
  if (!priorities.includes(text(e["priority"]))) return bad();
  if (e["override"] !== undefined && !priorities.includes(text(e["override"]))) return bad();
  if (e["priority"] !== (e["override"] ?? "normal")) return bad();
  // queueRefusal checks the self-wait and each cycle with dependencyRefusal of the live enqueue.
  if (e["after"] !== undefined) {
    if (kind !== "merge") return bad();
    prs(e["after"], 1);
  }
  if (e["left_unmerged"] !== undefined) {
    const after = e["after"] as number[] | undefined;
    if (!prs(e["left_unmerged"], 1).every((n) => after?.includes(n) === true)) return bad();
  }
  // The refresh order state (#352): only a waiting merge entry, a true flag, and broker times not after the export.
  const refreshed = ["conflicting", "refresh_ordered_at", "refresh_fallback_at", "refresh_acked"].some(
    (key) => e[key] !== undefined,
  );
  if (refreshed && (kind !== "merge" || e["state"] !== "waiting")) return bad();
  if (e["conflicting"] !== undefined && e["conflicting"] !== true) return bad();
  if (e["refresh_acked"] !== undefined && e["refresh_acked"] !== true) return bad();
  for (const key of ["refresh_ordered_at", "refresh_fallback_at"])
    if (e[key] !== undefined && whole(e[key]) > exported) return bad();
  const state = e["state"];
  // The merge train (#349): `solo` only as true on a merge entry; `train` only on a member (state `train`).
  if (e["solo"] !== undefined && (e["solo"] !== true || kind !== "merge")) return bad();
  if ((e["train"] !== undefined) !== (state === "train")) return bad();
  if (state === "train" && (kind !== "merge" || whole(e["train"]) < 1)) return bad();
  const lease = e["lease_id"];
  if (lease !== undefined && !/^[A-Za-z0-9_-]{16}$/.test(text(lease))) return bad();
  const time = (key: string): number | undefined => (e[key] === undefined ? undefined : whole(e[key]));
  const enqueued = time("enqueued_at");
  const reserved = time("reserved_until");
  const taken = time("taken_at");
  const hard = time("hard_limit");
  const expires = time("expires_at");
  if (enqueued !== undefined && enqueued > exported) return bad();
  if (state === "waiting" || state === "train") {
    if ([lease, reserved, taken, hard, expires].some((v) => v !== undefined)) return bad();
  } else if (state === "reserved") {
    if (kind !== "review" || lease === undefined || reserved === undefined || reserved > exported + RESERVE_MS)
      return bad();
    if ([taken, hard, expires].some((v) => v !== undefined)) return bad();
  } else if (state === "active") {
    if (lease === undefined || reserved !== undefined) return bad();
    if (taken === undefined || hard === undefined || expires === undefined) return bad();
    // The bounds of `next` and `heartbeat`: taken <= expires <= hard, hard <= taken + the hard limit of the kind,
    // and expires <= the last heartbeat + the window, so at most the export time + the window.
    if (taken > exported || hard > taken + hardLimitMs(kind) || taken > expires || expires > hard) return bad();
    if (expires > exported + QUEUE_TTL_MS) return bad();
  } else return bad();
  return e;
}

/**
 * One stored post-merge result (#190). A hold is only on a red result; its time is not after the export. Each text
 * field goes through `text` (no token form), and `by` is an actor text as `isReason` checks it: not empty, at most
 * 200 characters, no C0, DEL or C1 control character.
 */
function mainResult(value: unknown, exported: number): Json {
  const r = object(value);
  exact(r, MAIN_FIELDS);
  for (const v of Object.values(r)) if (typeof v === "string") text(v);
  if (!isBranch(r["base"]) || (r["result"] !== "green" && r["result"] !== "red")) return bad();
  if (!/^[a-f0-9]{40}$/.test(text(r["head"])) || whole(r["run"]) < 1 || typeof r["hold"] !== "boolean") return bad();
  if ((r["hold"] && r["result"] !== "red") || whole(r["at"]) > exported) return bad();
  if (!isReason(r["by"])) return bad();
  return r;
}

/**
 * The review results of #185: 1 to MAX_REVIEWS records, each an exact PR, head and base with a known verdict, the
 * agent of the review lease (an agent id) and a broker time at most the export time. One record for each PR, head and base.
 */
function reviewRecords(value: unknown, exported: number): void {
  if (!Array.isArray(value) || value.length < 1 || value.length > MAX_REVIEWS) return bad();
  const seen = new Set<string>();
  for (const item of value) {
    const r = object(item);
    exact(r, REVIEW_FIELDS);
    for (const v of Object.values(r)) if (typeof v === "string") text(v);
    const id = `${pr(r["pr"])} ${text(r["head"])} ${text(r["base"])}`;
    if (!/^[a-f0-9]{40}$/.test(String(r["head"])) || !isBranch(r["base"])) return bad();
    if (!VERDICTS.includes(text(r["verdict"]) as Verdict) || !isAgentId(text(r["agent"]))) return bad();
    if (whole(r["at"]) > exported || seen.has(id)) return bad();
    seen.add(id);
  }
}

/** Validate the `workflow` field of a format 2 snapshot. It throws `invalid channel backup` for a bad value. */
export function parseWorkflowState(value: unknown, exported: number): Json {
  const state = object(value);
  exact(state, ["entries", "serial", "rules", "manual"], ["main", "reviews", "train"]);
  if (state["main"] !== undefined) {
    if (!Array.isArray(state["main"]) || state["main"].length > MAX_MAIN_BASES) return bad();
    const bases = state["main"].map((r: unknown) => mainResult(r, exported)["base"]);
    if (new Set(bases).size !== bases.length) return bad();
  }
  const serial = whole(state["serial"]);
  // Each enqueue adds 1 to the serial: keep room so that the next ids stay exact integers.
  if (serial > MAX_COUNTER) return bad();
  const rules = object(state["rules"]);
  exact(rules, RULES, RULE_OPTIONAL);
  for (const key of RULES) {
    const n = whole(rules[key]);
    if (n < 1 || n > 32) return bad();
  }
  if (rules["require_clean_review"] !== undefined && rules["require_clean_review"] !== true) return bad();
  if (rules["refresh_order"] !== undefined && rules["refresh_order"] !== true) return bad();
  if (rules["bisect_red_main"] !== undefined && rules["bisect_red_main"] !== true) return bad();
  for (const key of QUEUE_MAX_RULES) if (rules[key] !== undefined && !isQueueMax(rules[key])) return bad();
  checkTrainRules(rules);
  if (state["reviews"] !== undefined) reviewRecords(state["reviews"], exported);
  const manual = state["manual"];
  if (manual !== null) {
    const hold = object(manual);
    exact(hold, ["hold", "reason"]);
    if (hold["hold"] !== true || !isReason(hold["reason"]) || holdsToken(text(hold["reason"]))) return bad();
  }
  if (!Array.isArray(state["entries"]) || state["entries"].length > MAX_ENTRIES) return bad();
  const entries = state["entries"].map((e: unknown) => entry(e, exported));
  // At most the cap of each kind. A limit lower than the count is valid: a lower limit removes no entry (#334).
  for (const kind of ["review", "merge"])
    if (entries.filter((e) => e["kind"] === kind).length > QUEUE_MAX_CAP) return bad();
  const ids = new Set<number>();
  const leases = new Set<string>();
  for (const e of entries) {
    const id = e["id"] as number;
    if (id > serial || ids.has(id)) return bad();
    ids.add(id);
    if (typeof e["lease_id"] === "string") {
      if (leases.has(e["lease_id"])) return bad();
      leases.add(e["lease_id"]);
    }
  }
  // The rules of the live queue: no equal entries, one merge entry for each PR, one active merge for each base,
  // one review lease for each PR and no `after` cycle.
  if (queueRefusal(entries as unknown as QueueEntry[]) !== null) return bad();
  // The trains and their members (#349): each entry in the state `train` needs its live train.
  if (state["train"] !== undefined) checkTrainBook(state["train"], entries, exported);
  else if (entries.some((e) => e["state"] === "train")) return bad();
  return state;
}

/** True if a validated queue state has a review reservation or an active review lease that is live at `now`. */
export function reviewsHeld(state: Json, now: number): boolean {
  return (state["entries"] as QueueEntry[]).some((e) => reviewHeld(e, now));
}

/** True if the queue of an empty target holds nothing that a restore would overwrite. */
export function workflowIsEmpty(storage: LogStorage): boolean {
  const state = exportWorkflow(storage);
  const rules = state["rules"] as Json;
  const defaults = emptyWorkflow()["rules"] as Json;
  return (
    // A queue limit that is not the default is queue state too (#247): a restore would overwrite it.
    RULES.every((key) => rules[key] === defaults[key]) &&
    (state["entries"] as unknown[]).length === 0 &&
    state["manual"] === null &&
    state["main"] === undefined &&
    // Review results and the clean-review rule are queue state too (#185): a restore would overwrite them.
    state["reviews"] === undefined &&
    rules["require_clean_review"] !== true &&
    rules["refresh_order"] !== true &&
    rules["bisect_red_main"] !== true &&
    // An entry limit that an admin set is queue state too (#334).
    QUEUE_MAX_RULES.every((key) => rules[key] === undefined) &&
    // A train rule and a train book are queue state too (#349).
    TRAIN_RULES.every((key) => rules[key] === undefined) &&
    state["train"] === undefined
  );
}

/** Write the queue state of a snapshot. Call it inside the restore transaction. */
export function restoreWorkflow(storage: LogStorage, state: Json): void {
  storage.sql.exec("CREATE TABLE IF NOT EXISTS workflow_state (id INTEGER PRIMARY KEY, body TEXT NOT NULL)");
  storage.sql.exec(
    "INSERT INTO workflow_state VALUES (1, ?) ON CONFLICT(id) DO UPDATE SET body = excluded.body",
    JSON.stringify(state),
  );
}
