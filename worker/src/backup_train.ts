// The merge train part of a format 2 channel snapshot (NeoTech/agent-swarm#349, docs/decisions/349-merge-train.md section 6.1): strict validation of the stored trains and the train rules; the invariants are those of worker/src/train_state.ts.
import { MAX_ENTRIES } from "./queue_invariants.js";
import { isBranch } from "./lease_rules.js";
import { isAgentId } from "./validate.js";
import { MAX_COUNTER } from "./log_limits.js";
import { TRAIN_NUMBERS, TRAIN_RULE_KEYS, isTrainRule, trainInForce } from "./train_rules.js";
import { TIMEOUT_ROWS_MAX } from "./train_state.js";
import {
  LANDING_MS,
  LIVE_STATES,
  MAX_CANDIDATES,
  TRAIN_TTL_MS,
  type TrainBook,
  type TrainEntry,
  trainRefusal,
} from "./train_state.js";

type Json = Record<string, unknown>;

/** The longest waits that the train rules permit: an admin can change a rule while a train runs. */
const MAX_START_MS = TRAIN_NUMBERS.train_start_min[1] * 60_000;
const MAX_TIMEOUT_MS = TRAIN_NUMBERS.train_timeout_min[1] * 60_000;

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
function exact(row: Json, required: string[], optional: string[] = []): void {
  const keys = Object.keys(row);
  if (!required.every((k) => Object.hasOwn(row, k)) || keys.some((k) => !required.includes(k) && !optional.includes(k)))
    bad();
}
const sha = (value: unknown): string => {
  if (typeof value !== "string" || !/^[a-f0-9]{40}$/.test(value)) return bad();
  return value;
};
const pr = (value: unknown): number => {
  const n = whole(value);
  if (n < 1 || n > 9_999_999_999) return bad();
  return n;
};
const prList = (value: unknown, min: number, max: number): number[] => {
  if (!Array.isArray(value) || value.length < min || value.length > max) return bad();
  const list = value.map(pr);
  if (new Set(list).size !== list.length) return bad();
  return list;
};

/** The train rule keys that the rules of a snapshot may hold. */
export const TRAIN_RULES: readonly string[] = TRAIN_RULE_KEYS;

/** Validate the stored train rules: `train` only as true (stored only when on), each other rule in its bounds. */
export function checkTrainRules(rules: Json): void {
  for (const key of TRAIN_RULE_KEYS) {
    if (rules[key] === undefined) continue;
    if (key === "train" ? rules[key] !== true : !isTrainRule(key, rules[key])) bad();
  }
  if (rules["train"] === true && rules["require_clean_review"] !== true) bad();
  const force = trainInForce(rules);
  if (force.train_timeout_min < force.train_job_min + 15) bad();
}

const CANDIDATE = ["n", "commit", "prs", "base_head", "open", "built_at", "start_deadline"];
const CANDIDATE_OPTIONAL = ["deadline", "run", "result", "confirmed"];
const TRAIN = ["id", "base", "state", "members", "landed", "candidates", "serial", "lease_id", "agent"];
const TRAIN_TIMES = ["expires_at", "hard_limit", "formed_at"];

function candidate(value: unknown, exported: number): void {
  const c = object(value);
  exact(c, CANDIDATE, CANDIDATE_OPTIONAL);
  if (whole(c["n"]) < 1 || typeof c["open"] !== "boolean") bad();
  sha(c["commit"]);
  sha(c["base_head"]);
  prList(c["prs"], 1, 8);
  const built = whole(c["built_at"]);
  if (built > exported || whole(c["start_deadline"]) < built) bad();
  // The start deadline counts from the build, and the deadline from the start of the gate run (train_desk.ts).
  if ((c["start_deadline"] as number) > built + MAX_START_MS) bad();
  const deadline = c["deadline"] === undefined ? built : whole(c["deadline"]);
  if (deadline < built || deadline > exported + MAX_TIMEOUT_MS) bad();
  if (c["run"] !== undefined && whole(c["run"]) < 1) bad();
  if (c["result"] !== undefined && c["result"] !== "green" && c["result"] !== "red") bad();
  if (c["result"] !== undefined && c["open"] === true) bad();
  if (c["confirmed"] !== undefined && (c["confirmed"] !== true || c["result"] === undefined)) bad();
}

function train(value: unknown, exported: number): void {
  const t = object(value);
  exact(t, [...TRAIN, ...TRAIN_TIMES], ["landing", "base_head"]);
  if (whole(t["id"]) < 1 || !isBranch(t["base"])) bad();
  if (!LIVE_STATES.includes(t["state"] as (typeof LIVE_STATES)[number])) bad();
  if (!Array.isArray(t["members"]) || t["members"].length > 8) bad();
  for (const m of t["members"]) {
    const member = object(m);
    exact(member, ["pr", "head", "entry"]);
    pr(member["pr"]);
    sha(member["head"]);
    if (whole(member["entry"]) < 1) bad();
  }
  prList(t["landed"], 0, 64);
  if (t["landing"] !== undefined) whole(t["landing"]);
  if (t["base_head"] !== undefined) sha(t["base_head"]);
  if (!Array.isArray(t["candidates"]) || t["candidates"].length > MAX_CANDIDATES) bad();
  for (const c of t["candidates"]) candidate(c, exported);
  if (whole(t["serial"]) > MAX_COUNTER) bad();
  if (typeof t["lease_id"] !== "string" || !/^[A-Za-z0-9_-]{16}$/.test(t["lease_id"])) bad();
  if (typeof t["agent"] !== "string" || !isAgentId(t["agent"])) bad();
  const [expires, hard, formed] = TRAIN_TIMES.map((key) => whole(t[key]));
  if (formed === undefined || expires === undefined || hard === undefined) return bad();
  if (formed > exported || expires > hard || expires > exported + TRAIN_TTL_MS) bad();
  // The longest hard limit that restartLease (train_form.ts) gives.
  if (hard > exported + MAX_START_MS + MAX_TIMEOUT_MS + LANDING_MS) bad();
}

/**
 * Validate the `train` field of the queue state of a snapshot: its shape, and the invariants of a live queue
 * (one live train for each base, members in the state `train`, no solo member with others, and so on).
 */
export function checkTrainBook(value: unknown, entries: readonly Json[], exported: number): void {
  const book = object(value);
  exact(book, ["serial", "live"], ["timeouts"]);
  if (whole(book["serial"]) > MAX_COUNTER) bad();
  if (!Array.isArray(book["live"]) || book["live"].length > MAX_ENTRIES) bad();
  for (const t of book["live"]) train(t, exported);
  if (book["timeouts"] !== undefined) {
    if (!Array.isArray(book["timeouts"]) || book["timeouts"].length > TIMEOUT_ROWS_MAX) bad();
    for (const r of book["timeouts"]) {
      const row = object(r);
      exact(row, ["base", "count"]);
      if (!isBranch(row["base"]) || whole(row["count"]) < 1) bad();
    }
  }
  // The cap, not the rule in force: an admin can lower `train_max` while a larger train still runs.
  if (trainRefusal(entries as unknown as TrainEntry[], book as unknown as TrainBook, 8) !== null) bad();
}
