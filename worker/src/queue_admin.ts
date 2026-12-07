// The admin queue rules, the admin cancel and the own-review check of `next` of NeoTech/agent-swarm#334 for worker/src/workflow_desk.ts: the stored rules, the rules in force and the audit text; broker state only.
import { queueMax } from "./queue_invariants.js";
import { applyTrainRules, trainRulesView } from "./train_rules.js";
import type { AuditWhat } from "./audit.js";
import { COORDINATOR_KEY } from "./lease_rules.js";
import { type Caller, isReason, permits } from "./token_rules.js";
import type { WorkflowInput } from "./workflow_rules.js";
import type { Entry, Event, State } from "./workflow_state.js";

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
  // The refresh order rule (#352): stored only when on, as require_clean_review.
  if (i.refresh_order === true) rules.refresh_order = true;
  if (i.refresh_order === false) delete rules.refresh_order;
  if (i.refresh_order !== undefined) changed.push(`refresh_order ${i.refresh_order}`);
  // The red-main bisect rule (#353): stored only when on. The broker only keeps it; the merger agent reads it.
  if (i.bisect_red_main === true) rules.bisect_red_main = true;
  if (i.bisect_red_main === false) delete rules.bisect_red_main;
  if (i.bisect_red_main !== undefined) changed.push(`bisect_red_main ${i.bisect_red_main}`);
  // The train rules (#349): stored only when set; `train` only when on.
  changed.push(...applyTrainRules(rules, i));
  return `queue rules: ${changed.length === 0 ? "no change" : changed.join(", ")}`;
}

/** The rules for an answer: the stored rules and the entry limits in force, also when they are the defaults. */
export function rulesView(rules: State["rules"]): State["rules"] {
  return {
    ...rules,
    review_queue_max: queueMax(rules, "review"),
    merge_queue_max: queueMax(rules, "merge"),
    // While train mode is on, each train rule in force, also the defaults (#349).
    ...trainRulesView(rules),
  };
}

/** True if `e` is a review entry of `agent`, in any state, that fits the PR, head and base of a `next` request. */
export function ownReview(e: Entry, agent: string, i: WorkflowInput): boolean {
  return (
    e.kind === "review" &&
    e.agent === agent &&
    (i.pr === undefined || e.pr === i.pr) &&
    (i.head === undefined || e.head === i.head) &&
    (i.base === undefined || e.base === i.base)
  );
}

type Pick = { target: Entry } | { error: string; message: string; status: number };

/**
 * The entry that a `cancel` removes, or the refusal. Without `agent` it is the own entry of the caller. With
 * `agent`, only an admin cancels the entry of that agent (#334). An active lease ends by its release or its
 * expiry, never by a cancel: so no two agents can hold it.
 */
export function cancelPick(entries: readonly Entry[], i: WorkflowInput, c: Caller, mine: Entry | undefined): Pick {
  if (i.agent !== undefined && c.role !== "admin")
    return {
      error: "forbidden",
      message: "only an admin can cancel the queue entry of a different agent",
      status: 403,
    };
  const target =
    i.agent === undefined
      ? mine
      : entries.find(
          (e) => e.kind === i.kind && e.pr === i.pr && e.head === i.head && e.base === i.base && e.agent === i.agent,
        );
  if (target === undefined)
    return i.agent === undefined
      ? { error: "not_holder", message: "you have no queue entry for this PR and head", status: 409 }
      : { error: "not_found", message: `${i.agent} has no queue entry for this PR, head and base`, status: 404 };
  if (target.state === "active")
    return { error: "not_holder", message: "an active lease needs its lease_id for release", status: 409 };
  // A member of a live train leaves only through the train (#349): the holder, the coordinator or an admin stops it.
  if (target.state === "train")
    return { error: "train_state", message: "the entry is in a live merge train: stop the train first", status: 409 };
  return { target };
}

/** The audit target of an admin cancel: the queue key, the PR, the head, the owner and the state. */
export function cancelTarget(e: Entry): string {
  return `${e.key} pr ${e.pr} head ${e.head} base ${e.base} of ${e.agent} (${e.state})`;
}

/**
 * The manual merge hold. The hold is channel-wide, so only the holder of the one channel key coordinator:main sets
 * and clears it; an admin always can. The role `coordinator` keeps the right for a time
 * (docs/decisions/192-coordinator-lease.md). Moved here from workflow_desk.ts for #349.
 */
export function holdCommand(
  s: State,
  i: WorkflowInput,
  c: Caller,
  event: Event,
  coordinates: boolean,
  audit: (op: AuditWhat, target: string, reason: string | undefined) => string | undefined,
): { status: number; body: unknown; auditLine?: string } {
  if (!coordinates && !permits(c.role, "force_release"))
    return {
      status: 403,
      body: {
        error: {
          code: "forbidden",
          message: `only the holder of the lease ${COORDINATOR_KEY} or an admin can set or clear a merge hold`,
        },
      },
    };
  // A hold and its clear always say why (docs/permissions.md, row 13). The parser checks it too.
  if (!isReason(i.reason))
    return { status: 400, body: { error: { code: "bad_request", message: "a merge hold needs a reason" } } };
  s.manual = i.hold === false ? null : { hold: true, reason: i.reason };
  event("merge_hold", undefined, i.reason);
  const how = coordinates ? `as holder of ${COORDINATOR_KEY}` : `as ${c.role}`;
  const auditLine = audit("merge_hold", `hold ${i.hold ? "on" : "off"} ${how}`, i.reason);
  // A cleared hold answers `{ hold: false }` as `list` does: `coor queue` refuses a JSON null.
  return { status: 200, body: s.manual ?? { hold: false }, ...(auditLine === undefined ? {} : { auditLine }) };
}
