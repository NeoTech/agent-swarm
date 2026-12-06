// The refresh order of NeoTech/agent-swarm#352 for worker/src/workflow_desk.ts: the optional rule, the directed order, the fallback to `all`, the skip in `next` and the new head in place; broker state and broker clock only, no GitHub call.
import type { Event, State, Entry } from "./workflow_state.js";

/** The time that the owner has to ACK an order before the broker sends it to `all` as a free task. */
export const ACK_WAIT_MS = 10 * 60_000;

/** The text of the order, as the issue words it. The head is the head of the entry: an order is for one head. */
export const orderText = (e: Pick<Entry, "pr" | "head">): string => `ORDER refresh #${e.pr} ${e.head}`;

/** True while the rule is on and the entry has a conflict report: `next` skips it (#352). */
export function awaitsRefresh(s: State, e: Entry): boolean {
  return s.rules.refresh_order === true && e.conflicting === true;
}

/** The entry at the front of the waiting merge entries of each base: the first of its base in queue order. */
function fronts(s: State): Entry[] {
  const seen = new Set<string>();
  const out: Entry[] = [];
  for (const e of s.entries) {
    if (e.kind !== "merge" || seen.has(e.base)) continue;
    seen.add(e.base);
    if (e.state === "waiting") out.push(e);
  }
  return out;
}

/**
 * Send the due orders. A front entry with a conflict report and no order gets one directed order to its agent. An
 * ordered entry with no ACK after ACK_WAIT_MS gets one order to `all`. Each is sent once, so a repeated report or a
 * tick sends nothing. With the rule off this sends nothing.
 *
 * It runs after each command, before the state is written. First it clears the order state of each entry that is
 * not a waiting merge entry (`next` took it, also after `conflicting false` or with the rule off): the backup
 * accepts the state only on a waiting merge entry (review of PR 356).
 */
export function sendOrders(s: State, now: number, event: Event): void {
  for (const e of s.entries) if (e.kind !== "merge" || e.state !== "waiting") clearOrder(e);
  if (s.rules.refresh_order !== true) return;
  for (const e of fronts(s)) {
    if (e.conflicting !== true) continue;
    if (e.refresh_ordered_at === undefined) {
      e.refresh_ordered_at = now;
      event("refresh_order", e, "conflicting PR at the front of the merge queue", { order: orderText(e) });
    } else if (e.refresh_acked !== true && e.refresh_fallback_at === undefined && now >= fallbackAt(e)) {
      e.refresh_fallback_at = now;
      // The fallback has no owner: `all` may take the refresh as a free task.
      event("refresh_order", { ...e, agent: "all" }, "no ACK in 10 minutes", { order: orderText(e) });
    }
  }
}

function fallbackAt(e: Entry): number {
  return (e.refresh_ordered_at ?? 0) + ACK_WAIT_MS;
}

/**
 * The time of the next fallback order, or null if none waits. The alarm of the channel needs it. Only a front entry
 * counts, as in `sendOrders`: an ordered entry that lost the front (a `fix-hold` entry passed it) gets no fallback
 * now, and a past time for it would fire the alarm again and again (review of PR 356). The request that gives the
 * entry its front back sets the alarm again.
 */
export function nextFallback(s: State): number | null {
  if (s.rules.refresh_order !== true) return null;
  const due = fronts(s)
    .filter((e) => e.conflicting === true && e.refresh_acked !== true && e.refresh_fallback_at === undefined)
    .filter((e) => e.refresh_ordered_at !== undefined)
    .map(fallbackAt);
  return due.length === 0 ? null : Math.min(...due);
}

/**
 * The entry that a new head of a PR replaces in place: a waiting merge entry of the same PR and base with a conflict
 * report or a sent order, with a different head. The entry keeps its id, so it keeps its place (#352): an owner that
 * refreshes before the entry is first does not lose it (review of PR 356). Only with the rule on.
 */
function orderedEntry(s: State, pr: number, base: string, head: string): Entry | undefined {
  if (s.rules.refresh_order !== true) return undefined;
  return s.entries.find(
    (e) =>
      e.kind === "merge" &&
      e.pr === pr &&
      e.base === base &&
      e.state === "waiting" &&
      e.head !== head &&
      (e.conflicting === true || e.refresh_ordered_at !== undefined),
  );
}

/**
 * Clear the conflict report and the order state of an entry: for a new head, and for an entry that left `waiting`.
 */
function clearOrder(e: Entry): void {
  delete e.conflicting;
  delete e.refresh_ordered_at;
  delete e.refresh_fallback_at;
  delete e.refresh_acked;
}

/** Give the entry its new head and clear its order state: the next conflict on the new head is a new order. */
function refreshInPlace(e: Entry, head: string, agent: string, now: number, event: Event): Entry {
  e.head = head;
  e.agent = agent;
  e.enqueued_at = now;
  clearOrder(e);
  event("queue_refreshed", e);
  return e;
}

type Answer = { status: number; body: unknown; entry?: Entry };

/**
 * The `conflict` report and the `refresh_ack` of one merge entry (#352). The report is data from any agent that can
 * queue: it only sets a flag on the entry of this head and base, so a stale head finds no entry. The order itself
 * goes out in `sendOrders`, in the same transaction.
 */
export function refreshCommand(
  s: State,
  i: { op: "conflict" | "refresh_ack"; pr?: number; head?: string; base?: string; conflicting?: boolean },
  agent: string,
  event: Event,
): Answer {
  const fail = (status: number, code: string, message: string): Answer => ({
    status,
    body: { error: { code, message } },
  });
  if (s.rules.refresh_order !== true)
    return fail(409, "rule_off", "the refresh order rule is off: an admin turns it on with queue rules");
  const e = s.entries.find((x) => x.kind === "merge" && x.pr === i.pr && x.head === i.head && x.base === i.base);
  if (e === undefined) return fail(404, "not_found", "no merge entry has this PR, head and base");
  if (e.state !== "waiting") return fail(409, "queue_held", "the merge entry is not waiting: it needs no refresh");
  if (i.op === "refresh_ack") {
    // Only the agent of the entry ACKs its order: an ACK of another agent would stop the fallback (review of PR 356).
    if (e.agent !== agent) return fail(403, "not_holder", "only the agent of the entry ACKs its refresh order");
    if (e.refresh_ordered_at === undefined) return fail(409, "not_ordered", "no refresh order was sent for this entry");
    if (e.refresh_acked !== true) {
      e.refresh_acked = true;
      event("refresh_ack", e, undefined, { acked_by: agent });
    }
  } else if (i.conflicting === true) e.conflicting = true;
  else delete e.conflicting;
  return { status: 200, body: e, entry: e };
}

/**
 * An enqueue of a new head for a PR whose refresh was ordered: the entry takes the head and keeps its place. The
 * answer is undefined when no entry waits for a refresh, so the normal enqueue goes on. `unreviewed` is the clean
 * review check of the desk: the new head needs the same review as any entry.
 */
export function enqueueRefreshed(
  s: State,
  i: { pr?: number; head?: string; base?: string },
  agent: string,
  now: number,
  event: Event,
  unreviewed: (e: Entry) => string | null,
): Answer | undefined {
  const head = i.head ?? "";
  const old = orderedEntry(s, i.pr ?? 0, i.base ?? "", head);
  if (old === undefined) return undefined;
  const missing = unreviewed({ ...old, head });
  if (missing !== null) return { status: 409, body: { error: { code: "review_required", message: missing } } };
  const e = refreshInPlace(old, head, agent, now, event);
  return { status: 200, body: e, entry: e };
}
