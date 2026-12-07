// Queue request validation for issue #82; PR identity fields and the broker protocol.
import { type Result, refuse } from "./protocol.js";
import { isBranch } from "./lease_rules.js";
import { holdsToken, isReason } from "./token_rules.js";
import { type ChurnRules, isChurnRule } from "./lease_churn.js";
import { parseObject } from "./validate.js";
import { VERDICTS, type Verdict } from "./review_record.js";
import { isQueueMax } from "./queue_invariants.js";
import { isAgentId } from "./validate.js";

export interface WorkflowInput {
  op:
    | "enqueue"
    | "next"
    | "check"
    | "release"
    | "cancel"
    | "list"
    | "rules"
    | "hold"
    | "priority"
    | "main_result"
    | "main_clear"
    | "conflict"
    | "refresh_ack";
  kind: "review" | "merge";
  pr?: number;
  head?: string;
  base?: string;
  /** The head branch of the PR: an optional link to the issue lease (NeoTech/agent-swarm#188). Only on enqueue. */
  branch?: string;
  /** The PRs that must leave the merge queue before this entry is served (NeoTech/agent-swarm#186). Only on a merge enqueue. */
  after?: number[];
  host?: string;
  lease_id?: string;
  review_limit?: number;
  host_limit?: number;
  agent_limit?: number;
  hold?: boolean;
  reason?: string;
  priority?: "normal" | "fix-hold";
  /** The run number of the post-merge workflow (NeoTech/agent-swarm#190). Only on `main_result`. */
  run?: number;
  /** The post-merge result of `head` on `base`. Only on `main_result`. */
  result?: "green" | "red";
  /** `main_clear` only: also forget the stored result of the base (#190). */
  reset?: boolean;
  /** The result of the review: only on the release of a review lease (NeoTech/agent-swarm#185). */
  verdict?: Verdict;
  /** The channel rule that refuses a merge without a clean review of its head (#185). Only on `rules`. */
  require_clean_review?: boolean;
  /** The lease churn rules of the channel (issue #264). Only on `rules`. */
  churn_cycles?: number;
  churn_window_min?: number;
  churn_short_min?: number;
  /** The entry limits of each kind (#334), 1 to QUEUE_MAX_CAP. Only on `rules`. */
  review_queue_max?: number;
  merge_queue_max?: number;
  /** The channel rule that orders a refresh of a conflicting PR at the front of the merge queue (#352). Only on `rules`. */
  refresh_order?: boolean;
  /** The channel rule that lets the merger agent bisect a red post-merge run of several merges (#353). Only on `rules`. */
  bisect_red_main?: boolean;
  /** `conflict` only: GitHub reports the PR as CONFLICTING (true) or not (false) (#352). */
  conflicting?: boolean;
  /** `cancel` only: the agent of the entry. An admin cancels the entry of a different agent with a reason (#334). */
  agent?: string;
}
const FIELDS: Record<WorkflowInput["op"], string[]> = {
  enqueue: ["pr", "head", "base", "host", "branch", "after"],
  next: ["pr", "head", "base"],
  check: ["pr", "head", "base", "lease_id"],
  release: ["pr", "head", "base", "lease_id", "verdict"],
  cancel: ["pr", "head", "base", "agent", "reason"],
  list: [],
  rules: [
    "review_limit",
    "host_limit",
    "agent_limit",
    "require_clean_review",
    "churn_cycles",
    "churn_window_min",
    "churn_short_min",
    "review_queue_max",
    "merge_queue_max",
    "refresh_order",
    "bisect_red_main",
    "reason",
  ],
  hold: ["hold", "reason"],
  priority: ["pr", "head", "base", "priority", "reason"],
  // The post-merge result of a base and its admin clear (NeoTech/agent-swarm#190).
  main_result: ["base", "head", "run", "result"],
  main_clear: ["base", "reason", "reset"],
  // The refresh order of a conflicting PR (#352).
  conflict: ["pr", "head", "base", "conflicting"],
  refresh_ack: ["pr", "head", "base"],
};
/** The fields that each operation needs. */
const NEEDED: Partial<Record<WorkflowInput["op"], string[]>> = {
  main_result: ["base", "head", "run", "result"],
  main_clear: ["base", "reason"],
  conflict: ["conflicting"],
};
/** The most dependencies of one merge entry. */
export const MAX_AFTER = 16;
/** A list of 1 to MAX_AFTER distinct PR numbers. */
function isAfter(value: unknown): value is number[] {
  return (
    Array.isArray(value) &&
    value.length >= 1 &&
    value.length <= MAX_AFTER &&
    new Set(value).size === value.length &&
    value.every((pr) => typeof pr === "number" && Number.isSafeInteger(pr) && pr >= 1 && pr <= 9_999_999_999)
  );
}
export function parseWorkflow(text: string): Result<WorkflowInput> {
  const parsed = parseObject(text);
  if (!parsed.ok) return parsed;
  const v = parsed.value;
  const bad = () => refuse(400, "bad_request", "invalid queue command");
  const op = v["op"];
  if (typeof op !== "string" || !Object.hasOwn(FIELDS, op)) return bad();
  const fields = FIELDS[op as WorkflowInput["op"]];
  if (Object.keys(v).some((k) => k !== "op" && k !== "kind" && !fields.includes(k))) return bad();
  if (v["kind"] !== "review" && v["kind"] !== "merge") return bad();
  for (const [key, value] of Object.entries(v)) {
    if (typeof value === "string" && holdsToken(value)) return bad();
    if (
      key === "pr" &&
      (typeof value !== "number" || !Number.isSafeInteger(value) || value < 1 || value > 9_999_999_999)
    )
      return bad();
    if (key === "after" && !isAfter(value)) return bad();
    if (key === "head" && (typeof value !== "string" || !/^[a-f0-9]{40}$/.test(value))) return bad();
    if ((key === "base" || key === "branch") && !isBranch(value)) return bad();
    if (key === "host" && (typeof value !== "string" || !/^[A-Za-z0-9_-]{1,64}$/.test(value))) return bad();
    if (key === "lease_id" && (typeof value !== "string" || !/^[A-Za-z0-9_-]{16}$/.test(value))) return bad();
    if (key.endsWith("_limit") && (typeof value !== "number" || !Number.isInteger(value) || value < 1 || value > 32))
      return bad();
    if (
      (key === "hold" ||
        key === "require_clean_review" ||
        key === "refresh_order" ||
        key === "bisect_red_main" ||
        key === "conflicting") &&
      typeof value !== "boolean"
    )
      return bad();
    if (key === "verdict" && !VERDICTS.includes(value as Verdict)) return bad();
    if (key.startsWith("churn_") && !isChurnRule(key as keyof ChurnRules, value)) return bad();
    if (key.endsWith("_queue_max") && !isQueueMax(value)) return bad();
    if (key === "agent" && (typeof value !== "string" || !isAgentId(value))) return bad();
    if (key === "reason" && !isReason(value)) return bad();
    if (key === "priority" && value !== "normal" && value !== "fix-hold") return bad();
    if (key === "run" && (typeof value !== "number" || !Number.isSafeInteger(value) || value < 1)) return bad();
    if (key === "result" && value !== "green" && value !== "red") return bad();
    if (key === "reset" && typeof value !== "boolean") return bad();
  }
  if ((NEEDED[op as WorkflowInput["op"]] ?? []).some((k) => v[k] === undefined)) return bad();
  if (
    (op === "main_result" || op === "main_clear" || op === "conflict" || op === "refresh_ack") &&
    v["kind"] !== "merge"
  )
    return bad();
  if (
    ["enqueue", "check", "release", "cancel", "priority", "conflict", "refresh_ack"].includes(op) &&
    (v["pr"] === undefined || v["head"] === undefined || v["base"] === undefined)
  )
    return bad();
  if (op === "enqueue" && v["kind"] === "review" && v["host"] === undefined) return bad();
  if (v["after"] !== undefined && v["kind"] !== "merge") return bad();
  if (v["verdict"] !== undefined && v["kind"] !== "review") return bad();
  if ((op === "release" || op === "check") && v["lease_id"] === undefined) return bad();
  if (["hold", "rules", "priority"].includes(op) && v["reason"] === undefined) return bad();
  // An admin cancel names the agent of the entry and says why; an own cancel has neither (#334).
  if (op === "cancel" && (v["agent"] === undefined) !== (v["reason"] === undefined)) return bad();
  if (op === "hold" && v["hold"] === undefined) return bad();
  if (op === "priority" && v["priority"] === undefined) return bad();
  return { ok: true, value: v as unknown as WorkflowInput };
}
