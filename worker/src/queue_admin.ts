// The admin queue rules and the admin cancel of NeoTech/agent-swarm#334 for worker/src/workflow_desk.ts: the stored rules, the rules in force and the audit text; broker state only.
import { queueMax } from "./queue_invariants.js";
import type { WorkflowInput } from "./workflow_rules.js";
import type { Entry, State } from "./workflow_state.js";

/** The number rules that `queue rules` stores when it gets them. */
const NUMBER_RULES = [
  "review_limit",
  "host_limit",
  "agent_limit",
  "churn_cycles",
  "churn_window_min",
  "churn_short_min",
  "review_queue_max",
  "merge_queue_max",
] as const;

/** Store the rules of one `rules` command. The answer is the audit target: each changed rule and its value. */
export function applyRules(rules: State["rules"], i: WorkflowInput): string {
  const changed: string[] = [];
  for (const key of NUMBER_RULES)
    if (i[key] !== undefined) {
      rules[key] = i[key];
      changed.push(`${key} ${i[key]}`);
    }
  // Stored only when on, so the state of a channel that never turns it on stays as before (#185).
  if (i.require_clean_review === true) rules.require_clean_review = true;
  if (i.require_clean_review === false) delete rules.require_clean_review;
  if (i.require_clean_review !== undefined) changed.push(`require_clean_review ${i.require_clean_review}`);
  return `queue rules: ${changed.length === 0 ? "no change" : changed.join(", ")}`;
}

/** The rules for an answer: the stored rules and the entry limits in force, also when they are the defaults. */
export function rulesView(rules: State["rules"]): State["rules"] {
  return { ...rules, review_queue_max: queueMax(rules, "review"), merge_queue_max: queueMax(rules, "merge") };
}

/** The audit target of an admin cancel: the queue key, the PR, the head, the owner and the state. */
export function cancelTarget(e: Entry): string {
  return `${e.key} pr ${e.pr} head ${e.head} base ${e.base} of ${e.agent} (${e.state})`;
}
