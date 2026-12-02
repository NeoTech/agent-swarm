// The post-merge result of a base branch and the red-main merge hold (NeoTech/agent-swarm#190); broker clock and the queue state of worker/src/workflow_desk.ts.
import type { Role } from "./token_rules.js";
import type { WorkflowInput } from "./workflow_rules.js";

/** The last post-merge result that the broker knows for one base branch. */
export interface MainResult {
  base: string;
  result: "green" | "red";
  /** The commit of the base that the run tested: 40 lowercase hex digits. */
  head: string;
  /** The run number of the post-merge workflow. A higher number is a newer run. */
  run: number;
  /** True while this red result holds the merges of the base. A green result or an admin clear makes it false. */
  hold: boolean;
  /** The broker time of the last change. */
  at: number;
  /** The actor of the last change. */
  by: string;
}

/** The most bases with a stored result in one channel. */
export const MAX_MAIN_BASES = 16;

export interface MainReport {
  base: string;
  head: string;
  run: number;
  result: "green" | "red";
}

/** What a report or a clear did: the answer, and the event and audit text of a change. */
export interface MainOutcome {
  status: number;
  body: unknown;
  /** Set when the stored state changed. */
  changed?: { event: "main_result" | "main_clear"; record: MainResult; audit?: string };
}

const refusal = (status: number, code: string, message: string): MainOutcome => ({
  status,
  body: { error: { code, message } },
});

/** The stored result of `base` that holds its merges, or undefined. */
export function redHold(results: readonly MainResult[] | undefined, base: string): MainResult | undefined {
  return results?.find((r) => r.base === base && r.hold);
}

/** The text of a red-main hold, for a refusal and the hold gauge. */
export function redHoldText(r: MainResult): string {
  return `${r.base} is red: post-merge run ${r.run} failed at ${r.head.slice(0, 12)}`;
}

const auditText = (r: MainResult): string =>
  `main hold ${r.hold ? "on" : "off"} for ${r.base}: post-merge run ${r.run} ${r.result} at ${r.head}`;

/**
 * Store one post-merge result. An older run, or the same run at a different
 * head, cannot change the stored result: a late green never clears a newer
 * red. The same report again changes nothing, also after an admin clear, so
 * a retry of the workflow step cannot hold the base again.
 */
export function reportMain(results: MainResult[], input: MainReport, actor: string, now: number): MainOutcome {
  const index = results.findIndex((r) => r.base === input.base);
  const old = results[index];
  if (old !== undefined) {
    if (input.run < old.run || (input.run === old.run && input.head !== old.head))
      return refusal(
        409,
        "stale_result",
        `post-merge run ${input.run} is not newer than the stored run ${old.run} of ${old.base}`,
      );
    if (input.run === old.run && input.result === old.result) return { status: 200, body: old };
  } else if (results.length >= MAX_MAIN_BASES)
    return refusal(413, "queue_full", `the channel keeps the result of at most ${MAX_MAIN_BASES} bases`);
  const record: MainResult = { ...input, hold: input.result === "red", at: now, by: actor };
  if (old === undefined) results.push(record);
  else results[index] = record;
  const audit = record.hold !== (old?.hold ?? false) ? auditText(record) : undefined;
  return { status: 200, body: record, changed: { event: "main_result", record, ...(audit ? { audit } : {}) } };
}

/**
 * Lift the red hold of `base` (an admin only; the desk checks the role). With `reset`, also forget the stored result:
 * the next report of any run number is accepted. It repairs a base after the workflow starts its run numbers again,
 * or after a false run number, and frees a slot of MAX_MAIN_BASES. A base with nothing to change answers
 * `{ base, hold: false }` and changes nothing.
 */
export function clearMain(results: MainResult[], base: string, actor: string, now: number, reset = false): MainOutcome {
  const index = results.findIndex((r) => r.base === base);
  const old = results[index];
  if (old === undefined || (!old.hold && !reset)) return { status: 200, body: { base, hold: false } };
  const record: MainResult = { ...old, hold: false, at: now, by: actor };
  if (reset) results.splice(index, 1);
  else results[index] = record;
  const audit = reset ? `main result reset for ${base}: ${auditText(record)}` : auditText(record);
  const body = reset ? { base, hold: false, reset: true } : record;
  return { status: 200, body, changed: { event: "main_clear", record: { ...record, ...body }, audit } };
}

/** The text of a 409 `merge_hold` for `base`: the manual hold first, as the gauge orders them. */
export function holdText(manual: boolean, results: readonly MainResult[] | undefined, base: string): string {
  const red = redHold(results, base);
  return manual || red === undefined ? "the channel has a merge hold" : redHoldText(red);
}

/**
 * Run `main_result` or `main_clear` on the stored results. Only the narrow role `ci-reporter` or an admin reports;
 * only an admin clears. The route checks the role first; this check stays so that no other path skips it.
 */
export function mainCommand(
  results: MainResult[],
  i: WorkflowInput,
  c: { role: Role; actor: string },
  now: number,
): MainOutcome {
  const clear = i.op === "main_clear";
  if (c.role !== "admin" && (clear || c.role !== "ci-reporter"))
    return refusal(403, "forbidden", `the role "${c.role}" cannot ${clear ? "clear" : "report"} a post-merge result`);
  const { base = "", head = "", run = 0, result = "red" } = i;
  return clear
    ? clearMain(results, base, c.actor, now, i.reset === true)
    : reportMain(results, { base, result, head, run }, c.actor, now);
}
