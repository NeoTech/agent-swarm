// The merge train operations of NeoTech/agent-swarm#349 (docs/decisions/349-merge-train.md sections 6.3, 8 and 9): built, started, result, confirm, land, done, stop, the train form of `check` and the `solo` flag; broker state only, no GitHub call.
import { clearLeft } from "./queue_order.js";
import { permits } from "./token_rules.js";
import { trainInForce } from "./train_rules.js";
import { decide } from "./train_split.js";
import { type Candidate, MAX_CANDIDATES, type Train, landingSet, liveTrain } from "./train_state.js";
import {
  type Answer,
  type TrainCtx,
  answer,
  endTrain,
  fail,
  holds,
  release,
  removeMember,
  restartLease,
  trainBody,
} from "./train_form.js";

const notHolder = () => fail("not_holder", "you do not hold the lease of this train");
const stale = (what: string) => fail("stale_result", `${what}: the candidate is unknown, closed or of an older run`);
const badState = (t: Train, op: string) => fail("train_state", `${op} does not fit the train state ${t.state}`);

/** The holder reasons of `train_stop` that name one member (section 9): the member leaves the queue. */
const LEAVES = /^(head moved|conflicts in candidate|not mergeable|merge commit unknown): #([0-9]{1,10})$/;
/** The holder reason of `train_stop` that marks a member `solo` (section 9, case 12). */
const SOLO = /^solo path: #([0-9]{1,10})$/;

/** Run one train operation. The desk calls it for each `train_*` op and for `solo`. */
export function trainCommand(ctx: TrainCtx): Answer {
  const { s, i } = ctx;
  if (i.op === "solo") return soloCommand(ctx);
  const base = i.base ?? "main";
  const t = liveTrain(s.train, base);
  if (s.rules.train !== true && t === undefined)
    return fail("train_off", "train mode is off and no train of this base is live");
  switch (i.op) {
    case "train_started":
    case "train_result":
      return report(ctx, t);
    case "train_stop":
      return stop(ctx, t);
    default:
      break;
  }
  if (!holds(t, ctx)) return notHolder();
  if (i.op === "train_built") return built(ctx, t);
  if (i.op === "train_confirm") return confirm(ctx, t);
  if (i.op === "train_land") return land(ctx, t);
  return done(ctx, t);
}

function built(ctx: TrainCtx, t: Train): Answer {
  const { s, i, now, event } = ctx;
  const split = trainInForce(s.rules).train_split;
  const prs = i.prs ?? [];
  const again = t.candidates.find(
    (c) => c.open && c.commit === i.candidate && c.prs.join() === prs.join() && c.base_head === i.base_head,
  );
  if (again !== undefined) return answer(t);
  if (!(t.state === "building" || t.state === "split" || (t.state === "testing" && split === "prefixes")))
    return badState(t, "train_built");
  if (t.base_head !== undefined && t.base_head !== i.base_head)
    return fail("stale_base", `the train base is ${t.base_head}: build each candidate on it`);
  if (prs.length < 1 || prs.length > t.members.length || prs.some((pr, k) => t.members[k]?.pr !== pr))
    return fail("bad_request", "prs must be a prefix of the members that are left, in order", 400);
  t.base_head ??= i.base_head;
  for (const c of t.candidates) if (split === "bisect" || c.base_head !== t.base_head) c.open = false;
  const start = trainInForce(s.rules).train_start_min * 60_000;
  const candidate: Candidate = {
    n: ++t.serial,
    commit: i.candidate ?? "",
    prs: [...prs],
    base_head: t.base_head ?? "",
    open: true,
    built_at: now,
    start_deadline: now + start,
  };
  t.candidates.push(candidate);
  while (t.candidates.length > MAX_CANDIDATES) {
    const old = t.candidates.findIndex((c) => !c.open);
    t.candidates.splice(old === -1 ? 0 : old, 1);
  }
  t.state = "testing";
  restartLease(s, t, now);
  event("train_testing", undefined, undefined, trainBody(t, { candidate: candidate.commit, prs }));
  return answer(t);
}

/** `train_started` and `train_result`: the gate workflow (`ci-reporter`) or an admin. The broker trusts the token. */
function report(ctx: TrainCtx, t: Train | undefined): Answer {
  const { s, i, c, now, event } = ctx;
  if (c.role !== "admin" && c.role !== "ci-reporter")
    return fail("forbidden", `the role "${c.role}" cannot report a train gate run`, 403);
  if (t === undefined || t.id !== i.train) return stale("no live train has this id");
  const cand = [...t.candidates].reverse().find((x) => x.commit === i.candidate);
  if (cand === undefined) return stale("unknown candidate");
  if (i.op === "train_started") {
    // The candidate check comes first: a closed candidate is stale in each state.
    if (!cand.open) return stale("closed candidate");
    if (t.state !== "testing") return badState(t, "train_started");
    if (cand.run !== undefined) return cand.run === i.run ? answer(t) : stale("a different run");
    cand.run = i.run;
    cand.deadline = now + trainInForce(s.rules).train_timeout_min * 60_000;
    event("train_testing", undefined, undefined, trainBody(t, { candidate: cand.commit, run: i.run }));
    return answer(t);
  }
  if (!cand.open)
    return cand.result === i.result && cand.run === i.run ? answer(t) : stale("closed candidate or older run");
  if (cand.run !== undefined && cand.run !== i.run) return stale("a different run");
  cand.run = i.run;
  cand.result = i.result;
  cand.open = false;
  const row = s.train?.timeouts?.find((r) => r.base === t.base);
  if (row !== undefined && s.train?.timeouts !== undefined)
    s.train.timeouts = s.train.timeouts.filter((r) => r !== row);
  const auditLine =
    c.role === "admin" ? ctx.audit("train_result", `train ${t.id} ${cand.commit}`, i.result) : undefined;
  event("train_result", undefined, undefined, trainBody(t, { candidate: cand.commit, run: i.run, result: i.result }));
  const out = apply(ctx, t);
  return auditLine === undefined ? out : { ...out, auditLine };
}

/**
 * Apply the decision of the results (train_split.ts). A decision that removes a PR or splits rests on a red
 * result: the holder confirms it at GitHub first (`train_confirm`), so a red message alone removes no PR.
 */
function apply(ctx: TrainCtx, t: Train): Answer {
  const { s, event } = ctx;
  const d = decide(t);
  if (d.kind === "wait") return answer(t);
  for (const c of t.candidates) c.open = false;
  if (d.kind === "green") {
    t.state = "green";
    t.landing = d.landing;
    return answer(t);
  }
  if (d.red.confirmed !== true || (d.kind === "failed" && d.green !== undefined && d.green.confirmed !== true)) {
    t.state = "red";
    return answer(t);
  }
  if (d.kind === "split") {
    t.state = "split";
    event("train_split", undefined, undefined, trainBody(t, { candidate: d.red.commit, run: d.red.run }));
    return answer(t);
  }
  const failed = t.members[d.failed];
  if (failed === undefined) return answer(t);
  const reason = `red in candidate ${d.red.commit} run ${d.red.run ?? 0}`;
  event("train_split", undefined, reason, trainBody(t, { failed: failed.pr, candidate: d.red.commit }));
  release(s, t, d.failed + 1);
  removeMember(ctx, t, failed.pr, reason);
  if (d.failed === 0) return endTrain(ctx, t, "void", `red: #${failed.pr}`, { failed: failed.pr });
  t.state = "green";
  t.landing = t.members.length;
  return answer(t);
}

/**
 * The holder read the run of a candidate at GitHub (section 8, step 4): a red one, or the green prefix below a red
 * one that a removal rests on.
 */
function confirm(ctx: TrainCtx, t: Train): Answer {
  const { i } = ctx;
  const read = t.candidates.find(
    (c) => c.commit === i.candidate && c.result !== undefined && c.run === i.run && c.base_head === t.base_head,
  );
  if (read === undefined) return stale("no result of this candidate and run on the train base");
  read.confirmed = true;
  return t.state === "red" ? apply(ctx, t) : answer(t);
}

function land(ctx: TrainCtx, t: Train): Answer {
  const { s, i, now, event } = ctx;
  if (t.state !== "green" && t.state !== "landing") return badState(t, "train_land");
  const next = landingSet(t)[0];
  if (next === undefined || next.pr !== i.pr || next.head !== i.head)
    return fail("train_state", "train_land takes only the next member of the landing set, in order");
  const e = s.entries.find((x) => x.id === next.entry);
  t.members.shift();
  t.landing = (t.landing ?? 1) - 1;
  t.landed.push(next.pr);
  if (e !== undefined) {
    s.entries = s.entries.filter((x) => x !== e);
    clearLeft(s.entries, e.pr);
    event("queue_released", e, "landed by train", { train: t.id, main_head: i.main_head });
  }
  if (i.base_moved === true) return endTrain(ctx, t, "stopped", "base moved", { pr: next.pr, main_head: i.main_head });
  t.base_head = i.main_head;
  t.state = "landing";
  restartLease(s, t, now);
  return answer(t);
}

function done(ctx: TrainCtx, t: Train): Answer {
  const { i, event } = ctx;
  if (t.state !== "landing" || (t.landing ?? 0) !== 0) return badState(t, "train_done");
  if (i.main_head !== t.base_head) return fail("stale_base", "main_head is not the merge commit of the last land");
  if (i.tree_match === false)
    event(
      "train_untested",
      undefined,
      "the tree on the base is not the tested tree",
      trainBody(t, { main_head: i.main_head }),
    );
  if (t.members.length === 0)
    return endTrain(ctx, t, "landed", "landed", { main_head: i.main_head, tree_match: i.tree_match });
  // A tested prefix landed: the members that are left are built again on the new train base.
  event("train_landed", undefined, "tested prefix", trainBody(t, { partial: true, main_head: i.main_head }));
  delete t.landing;
  t.candidates = [];
  t.state = "building";
  return answer(t);
}

/** `train_stop`: the holder, the coordinator or an admin. Stopped during a landing, else void (section 9). */
function stop(ctx: TrainCtx, t: Train | undefined): Answer {
  const { s, i, c } = ctx;
  const holder = i.lease_id !== undefined && holds(t, ctx);
  if (i.lease_id !== undefined && !holder) return notHolder();
  if (!holder && !ctx.coordinates && !permits(c.role, "force_release"))
    return fail("forbidden", "only the train lease holder, the coordinator or an admin stops a train", 403);
  if (t === undefined || t.id !== i.train) return fail("not_found", "no live train of this base has this id", 404);
  const reason = i.reason ?? "";
  if (holder) {
    const leaves = LEAVES.exec(reason);
    if (leaves !== null) removeMember(ctx, t, Number(leaves[2]), reason);
    const solo = SOLO.exec(reason);
    const member = solo === null ? undefined : t.members.find((m) => m.pr === Number(solo[1]));
    const e = member === undefined ? undefined : s.entries.find((x) => x.id === member.entry);
    if (e !== undefined) e.solo = true;
  }
  const auditLine = ctx.audit("train_stop", `train ${t.id} of ${t.base} (${t.state})`, reason);
  const out = endTrain(ctx, t, t.state === "landing" ? "stopped" : "void", reason);
  return auditLine === undefined ? out : { ...out, auditLine };
}

/** The train form of `check` (section 6.3): immediately before each `gh pr merge` of a member. */
export function trainCheck(ctx: TrainCtx): Answer {
  const { s, i } = ctx;
  const t = liveTrain(s.train, i.base ?? "main");
  if (!holds(t, ctx)) return notHolder();
  if (t.state !== "green" && t.state !== "landing") return badState(t, "check");
  const next = landingSet(t)[0];
  if (next === undefined || next.pr !== i.pr || next.head !== i.head)
    return fail("not_holder", "this PR and head are not the next member of the landing set");
  const e = s.entries.find((x) => x.id === next.entry);
  if (e === undefined) return notHolder();
  if (!ctx.allowed(e)) return ctx.holdRefusal(t.base);
  const missing = ctx.unreviewed(e);
  return missing === null ? answer(t) : fail("review_required", missing);
}

/**
 * The `solo` flag of a merge entry (section 10, rule 2). Each worker can set it: more isolation is never less safe.
 * Only an admin clears it, with a reason. A member of a train with other members is not changed: the holder stops
 * that train with the reason `solo path: #N`.
 */
function soloCommand(ctx: TrainCtx): Answer {
  const { s, i, c, event } = ctx;
  if (i.solo === false && c.role !== "admin") return fail("forbidden", "only an admin clears solo", 403);
  const e = s.entries.find((x) => x.kind === "merge" && x.pr === i.pr && x.head === i.head && x.base === i.base);
  if (e === undefined) return fail("not_found", "no merge entry has this PR, head and base", 404);
  if (e.state === "train") return fail("train_state", "the entry is in a live train: stop the train first");
  if (i.solo === true) e.solo = true;
  else delete e.solo;
  event("queue_solo", e, i.reason, { solo: i.solo === true });
  const auditLine =
    i.solo === false ? ctx.audit("queue_solo", `merge pr ${e.pr} head ${e.head} solo off`, i.reason) : undefined;
  return { status: 200, body: e, ...(auditLine === undefined ? {} : { auditLine }) };
}
