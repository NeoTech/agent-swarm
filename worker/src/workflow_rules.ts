// Queue request validation for issue #82; GitHub REST pull request fields and the broker protocol.
import { type Result, refuse } from "./protocol.js";
import { holdsToken, isReason } from "./token_rules.js";
import { parseObject } from "./validate.js";

export interface WorkflowInput {
  op: "enqueue" | "next" | "check" | "release" | "cancel" | "list" | "rules" | "hold" | "priority";
  kind: "review" | "merge";
  pr?: number;
  head?: string;
  base?: string;
  host?: string;
  lease_id?: string;
  review_limit?: number;
  host_limit?: number;
  agent_limit?: number;
  hold?: boolean;
  reason?: string;
  priority?: "normal" | "fix-hold";
}
const FIELDS: Record<WorkflowInput["op"], string[]> = {
  enqueue: ["pr", "head", "base", "host"],
  next: ["pr", "head", "base"],
  check: ["pr", "head", "base", "lease_id"],
  release: ["pr", "head", "base", "lease_id"],
  cancel: ["pr", "head", "base"],
  list: [],
  rules: ["review_limit", "host_limit", "agent_limit", "reason"],
  hold: ["hold", "reason"],
  priority: ["pr", "head", "base", "priority", "reason"],
};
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
    if (key === "head" && (typeof value !== "string" || !/^[a-f0-9]{40}$/.test(value))) return bad();
    if (
      key === "base" &&
      (typeof value !== "string" ||
        !/^[A-Za-z0-9][A-Za-z0-9._/-]{0,199}$/.test(value) ||
        value.includes("..") ||
        value.includes("//"))
    )
      return bad();
    if (key === "host" && (typeof value !== "string" || !/^[A-Za-z0-9_-]{1,64}$/.test(value))) return bad();
    if (key === "lease_id" && (typeof value !== "string" || !/^[A-Za-z0-9_-]{16}$/.test(value))) return bad();
    if (key.endsWith("_limit") && (typeof value !== "number" || !Number.isInteger(value) || value < 1 || value > 32))
      return bad();
    if (key === "hold" && typeof value !== "boolean") return bad();
    if (key === "reason" && !isReason(value)) return bad();
    if (key === "priority" && value !== "normal" && value !== "fix-hold") return bad();
  }
  if (
    ["enqueue", "check", "release", "cancel", "priority"].includes(op) &&
    (v["pr"] === undefined || v["head"] === undefined || v["base"] === undefined)
  )
    return bad();
  if (op === "enqueue" && v["kind"] === "review" && v["host"] === undefined) return bad();
  if ((op === "release" || op === "check") && v["lease_id"] === undefined) return bad();
  if (["hold", "rules", "priority"].includes(op) && v["reason"] === undefined) return bad();
  if (op === "hold" && v["hold"] === undefined) return bad();
  if (op === "priority" && v["priority"] === undefined) return bad();
  return { ok: true, value: v as unknown as WorkflowInput };
}
export interface PullFact {
  head: string;
  base: string;
  open: boolean;
  changes: boolean;
  fixes: number[];
}
export interface WorkflowFacts {
  mode: "agent" | "github";
  pulls: Map<number, PullFact>;
  holds: number[];
}
