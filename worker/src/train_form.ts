// Merge train formation, the train lease, the gate alarm and the end of a train (NeoTech/agent-swarm#349, docs/decisions/349-merge-train.md sections 6.2, 6.5 and 9); broker state and broker clock only.
import type { AuditWhat } from "./audit.js";
import { randomLeaseId } from "./lease_desk.js";
import { mergeSlotHeld } from "./queue_invariants.js";
import { noteLeft } from "./queue_order.js";
import { awaitsRefresh } from "./queue_refresh.js";
import type { Caller } from "./token_rules.js";
import { trainInForce } from "./train_rules.js";
import {
  type EndState,
  LANDING_MS,
  TIMEOUT_ROWS_MAX,
  TRAIN_TTL_MS,
  type Train,
  type TrainBook,
  liveTrain,
} from "./train_state.js";
import type { WorkflowInput } from "./workflow_rules.js";
import type { Entry, Event, State } from "./workflow_state.js";

export type Answer = { status: number; body: unknown; auditLine?: string };

/** What the train code needs from the queue desk: the request, the clock and the checks of a classic merge. */
export interface TrainCtx {
  s: State;
  i: WorkflowInput;
  c: Caller;
  now: number;
  event: Event;
  /** The manual hold and the red-main hold pass the entry (only `fix-hold` passes a hold). */
  allowed: (e: Entry) => boolean;
  /** The clean review refusal of the entry, or null. */
  unreviewed: (e: Entry) => string | null;
  /** True if a queued dependency that is not one of `members` holds the entry back. */
  blocked: (e: Entry, members: readonly number[]) => boolean;
  holdRefusal: (base: string) => Answer;
  /** The leases of the caller outside the queue: the token lease limit counts them. */
  legacyHeld: number;
  /** True if the caller holds the coordinator lease. */
  coordinates: boolean;
  audit: (op: AuditWhat, target: string, reason: string | undefined) => string | undefined;
}

export const fail = (code: string, message: string, status = 409): Answer => ({
  status,
  body: { error: { code, message } },
});

/** The train for an answer. */
export const answer = (t: Train, status = 200, end?: { state: EndState; reason: string }): Answer => ({
  status,
  body: { train: { ...t, ...(end ?? {}) } },
});

/** The event body of a train: never a token, only ids, PRs, heads, commits and runs. */
export function trainBody(t: Train, extra: object = {}): object {
  return {
    train: t.id,
    base: t.base,
    state: t.state,
    members: t.members.map((m) => ({ pr: m.pr, head: m.head })),
    landed: t.landed,
    ...extra,
  };
}

/** True while the merge kind of `base` runs in train mode: the rule is on, or a train of the base still runs. */
export function trainActive(s: State, base: string): boolean {
  return s.rules.train === true || liveTrain(s.train, base) !== undefined;
}

/** A merge entry that goes alone: `solo`, or the fix of a red main (`fix-hold`, section 10 rule 4). */
export const alone = (e: Entry): boolean => e.solo === true || e.override === "fix-hold";

/** The hard limit of the train lease from now: one gate wait, one gate run and the landing (section 6.5). */
export function restartLease(s: State, t: Train, now: number): void {
  const rules = trainInForce(s.rules);
  t.hard_limit = now + (rules.train_start_min + rules.train_timeout_min) * 60_000 + LANDING_MS;
  t.expires_at = Math.min(Math.max(t.expires_at, now + TRAIN_TTL_MS), t.hard_limit);
}

/** True if the caller holds the lease of this train. */
export function holds(t: Train | undefined, ctx: TrainCtx): t is Train {
  const { i, c, now } = ctx;
  return t !== undefined && t.id === i.train && t.lease_id === i.lease_id && t.agent === c.agent && t.expires_at > now;
}

/** Remove a member from the queue (a red result, a moved head, a conflict): its agent gets `train_removed`. */
export function removeMember(ctx: TrainCtx, t: Train, pr: number, reason: string): void {
  const { s, event } = ctx;
  const m = t.members.find((x) => x.pr === pr);
  if (m === undefined) return;
  t.members = t.members.filter((x) => x !== m);
  const e = s.entries.find((x) => x.id === m.entry);
  if (e === undefined) return;
  s.entries = s.entries.filter((x) => x !== e);
  noteLeft(s.entries, e.pr);
  event("train_removed", e, reason, { train: t.id });
}

/** Give the members after index `from` back to `waiting` at their old place (their entry ids keep the order). */
export function release(s: State, t: Train, from: number): void {
  for (const m of t.members.slice(from)) {
    const e = s.entries.find((x) => x.id === m.entry);
    if (e !== undefined) {
      e.state = "waiting";
      delete e.train;
    }
  }
  t.members = t.members.slice(0, from);
}

/** End a train: each member that is left goes back to `waiting`; the train leaves the book. */
export function endTrain(ctx: TrainCtx, t: Train, state: EndState, reason: string, extra: object = {}): Answer {
  const { s, event } = ctx;
  release(s, t, 0);
  delete t.landing;
  for (const c of t.candidates) c.open = false;
  if (s.train !== undefined) s.train.live = s.train.live.filter((x) => x !== t);
  event(`train_${state}`, undefined, reason, trainBody(t, extra));
  return answer(t, 200, { state, reason });
}

/**
 * `next` of the merge kind in train mode (section 6.2). The holder gets its train again. An expired train lease
 * goes to the next caller with a new lease id: the train stays (section 9, case 9). With no live train, a new
 * train forms in this transaction from the head of the queue.
 */
export function trainNext(ctx: TrainCtx, base: string): Answer {
  const { s, c, now, event } = ctx;
  const t = liveTrain(s.train, base);
  const held =
    s.entries.filter((e) => e.state === "active" && e.agent === c.agent).length +
    (s.train?.live.filter((x) => x.agent === c.agent && x.expires_at > now).length ?? 0) +
    ctx.legacyHeld;
  if (t !== undefined) {
    if (t.agent === c.agent && t.expires_at > now) return answer(t);
    if (t.expires_at > now) return fail("lease_held", "the train lease of this base is held");
    if (c.limits !== null && held >= c.limits.leases) return fail("lease_limit", "the token lease limit is full");
    t.agent = c.agent;
    t.lease_id = randomLeaseId();
    t.expires_at = now;
    restartLease(s, t, now);
    event("train_taken", undefined, "the train lease expired", trainBody(t, { agent: c.agent }));
    return answer(t, 201);
  }
  if (s.rules.train !== true) return fail("train_off", "train mode is off and no train of this base is live");
  if (mergeSlotHeld(s.entries, base)) return fail("lease_held", "the merge lease of this base is held");
  const queued = s.entries.filter((e) => e.kind === "merge" && e.base === base && e.state === "waiting");
  const passed = queued.filter(ctx.allowed);
  if (passed.length === 0)
    return queued.length > 0 ? ctx.holdRefusal(base) : fail("queue_wait", "no queue entry is ready for you");
  // An entry with a conflict flag while `refresh_order` is on is not eligible (#352): the formation skips it and
  // does not end there, and the entry keeps its place (record section 6.2).
  const allowed = passed.filter((e) => !awaitsRefresh(s, e));
  if (allowed.length === 0)
    return fail("queue_wait", "each ready merge entry of this base waits for its refresh (conflicting PR)");
  const max = trainInForce(s.rules).train_max;
  const members: Entry[] = [];
  for (const e of allowed) {
    const prs = members.map((m) => m.pr);
    if (members.length === 0) {
      // The first member is the entry that a classic `next` serves: it skips a blocked or unreviewed entry.
      if (ctx.blocked(e, prs) || ctx.unreviewed(e) !== null) continue;
      members.push(e);
      if (alone(e)) break;
      continue;
    }
    // After the first member, the first entry that fails a rule ends the formation: no entry passes an earlier one.
    if (members.length >= max || alone(e) || ctx.blocked(e, prs) || ctx.unreviewed(e) !== null) break;
    members.push(e);
  }
  if (members.length === 0)
    return allowed.some((e) => !ctx.blocked(e, []))
      ? fail("review_required", "no merge entry of this base has a clean review of its head")
      : fail("queue_wait", "each merge entry of this base waits for a dependency in the queue");
  if (c.limits !== null && held >= c.limits.leases) return fail("lease_limit", "the token lease limit is full");
  const book: TrainBook = (s.train ??= { serial: 0, live: [] });
  const train: Train = {
    id: ++book.serial,
    base,
    state: "building",
    members: members.map((e) => ({ pr: e.pr, head: e.head, entry: e.id })),
    landed: [],
    candidates: [],
    serial: 0,
    lease_id: randomLeaseId(),
    agent: c.agent,
    expires_at: now,
    hard_limit: now,
    formed_at: now,
  };
  restartLease(s, train, now);
  for (const e of members) {
    e.state = "train";
    e.train = train.id;
  }
  book.live.push(train);
  event("train_formed", undefined, undefined, trainBody(train, { agent: c.agent }));
  return answer(train, 201);
}

/**
 * The gate alarm (section 9, case 2): an open candidate with no `train_started` before its start deadline, or no
 * result before its deadline, voids the train. Two timeouts in a row on one base set the manual hold.
 */
export function trainTick(ctx: TrainCtx): void {
  const { s, now, event } = ctx;
  for (const t of [...(s.train?.live ?? [])]) {
    if (t.state !== "testing") continue;
    const late = t.candidates.some((c) => c.open && (c.deadline ?? c.start_deadline) <= now);
    if (!late) continue;
    endTrain(ctx, t, "void", "gate timeout");
    const book = s.train;
    if (book === undefined) continue;
    const timeouts = (book.timeouts ??= []);
    const row = timeouts.find((r) => r.base === t.base);
    if (row === undefined) {
      timeouts.push({ base: t.base, count: 1 });
      if (timeouts.length > TIMEOUT_ROWS_MAX) timeouts.shift();
    } else row.count += 1;
    if ((row?.count ?? 1) >= 2 && s.manual?.hold !== true) {
      s.manual = { hold: true, reason: "train gate timeout" };
      event("merge_hold", undefined, "train gate timeout");
    }
  }
}

/** The next gate deadline of an open candidate, for the alarm of the channel, or null. */
export function nextTrainDeadline(s: State): number | null {
  const times = (s.train?.live ?? [])
    .filter((t) => t.state === "testing")
    .flatMap((t) => t.candidates.filter((c) => c.open).map((c) => c.deadline ?? c.start_deadline));
  return times.length === 0 ? null : Math.min(...times);
}

/** The heartbeat of the train lease: the same window as a queue lease, never past its hard limit. */
export function trainHeartbeat(s: State, agent: string, now: number): void {
  for (const t of s.train?.live ?? [])
    if (t.agent === agent && t.expires_at > now)
      t.expires_at = Math.min(Math.max(t.expires_at, now + TRAIN_TTL_MS), t.hard_limit);
}
