// The review result on the merge entry of NeoTech/agent-swarm#185: the verdict of the review slot, the warning on a merge entry without a clean review of its head, and the opt-in refusal; local SQLite, broker clock, no GitHub.

import { test } from "node:test";
import assert from "node:assert/strict";
import { MessageLog } from "../dist/log.js";
import { exportWorkflow, workflowIsEmpty } from "../dist/backup_workflow.js";
import { WorkflowDesk } from "../dist/workflow_desk.js";
import { parseWorkflow } from "../dist/workflow_rules.js";
import { MAX_REVIEWS } from "../dist/review_record.js";
import { storage } from "./support/sqlite.mjs";

const T0 = Date.UTC(2026, 11, 2, 12);
const CHANNEL = "example/repo";
const HEAD = "a".repeat(40);
const NEW_HEAD = "b".repeat(40);
const caller = (agent, role = "worker") => ({ agent, role, actor: agent, limits: null });

function fixture() {
  const store = storage();
  const desk = new WorkflowDesk(store, new MessageLog(store));
  let now = T0;
  const run = (input, agent = "author", role = "worker") => desk.run(CHANNEL, input, caller(agent, role), now++);
  const id = (kind, pr, head = HEAD) => ({ kind, pr, head, base: "main" });
  /** One review of `pr` at `head` by `reviewer`, released with `verdict` (none: an old client). */
  function review(pr, verdict, head = HEAD, reviewer = "reviewer") {
    good(run({ op: "enqueue", ...id("review", pr, head), host: reviewer }, reviewer));
    const lease = good(run({ op: "next", ...id("review", pr, head) }, reviewer));
    const release = { op: "release", ...id("review", pr, head), lease_id: lease.lease_id };
    return run(verdict === undefined ? release : { ...release, verdict }, reviewer);
  }
  const merge = (pr, head = HEAD, agent = "author") => run({ op: "enqueue", ...id("merge", pr, head) }, agent);
  const rule = (on, role = "admin") =>
    run({ op: "rules", kind: "merge", require_clean_review: on, reason: "clean review gate" }, "admin-a", role);
  const list = () => good(run({ op: "list", kind: "merge" })).entries;
  return { store, desk, run, id, review, merge, rule, list };
}
function good(answer) {
  assert.ok(answer.status >= 200 && answer.status < 300, JSON.stringify(answer.body));
  return answer.body;
}
function code(answer) {
  assert.ok(answer.status >= 400, `refusal expected: ${JSON.stringify(answer.body)}`);
  return answer.body.error.code;
}

test("a clean review of the exact head shows on the merge entry, with no warning", () => {
  const f = fixture();
  const released = f.review(7, "clean");
  assert.equal(good(released).state, "active");
  const event = released.messages.find((m) => m.event === "queue_released");
  assert.equal(JSON.parse(event.body).verdict, "clean", "the release event says the verdict");
  const entry = good(f.merge(7));
  assert.equal(entry.review.verdict, "clean");
  assert.equal(entry.review.agent, "reviewer");
  assert.equal(typeof entry.review.at, "number");
  assert.equal("review_warning" in entry, false);
  assert.equal(f.list()[0].review.verdict, "clean");
});

test("a merge entry without a clean review of its head has a warning, but the broker still takes it", () => {
  const f = fixture();
  const answer = f.merge(7);
  assert.equal(answer.status, 201, "the first step only warns");
  assert.equal(answer.body.review_warning, "no_review");
  assert.equal("review" in answer.body, false);
  const event = answer.messages.find((m) => m.event === "queue_enqueued");
  assert.equal(JSON.parse(event.body).review_warning, "no_review", "a monitor sees the warning");
  const taken = good(f.run({ op: "next", kind: "merge", base: "main" }));
  assert.equal(taken.state, "active");
  assert.equal(taken.review_warning, "no_review");
  const check = good(f.run({ op: "check", ...f.id("merge", 7), lease_id: taken.lease_id }));
  assert.equal(check.review_warning, "no_review");
});

test("a review of a different head is stale, and a changes verdict warns until a clean review replaces it", () => {
  const f = fixture();
  good(f.review(7, "clean", HEAD));
  assert.equal(good(f.merge(7, NEW_HEAD)).review_warning, "stale_review");
  good(f.review(7, "changes", NEW_HEAD, "second-reviewer"));
  const [entry] = f.list();
  assert.equal(entry.review_warning, "changes_requested");
  assert.equal(entry.review.verdict, "changes");
  good(f.review(7, "clean", NEW_HEAD));
  const [after] = f.list();
  assert.equal("review_warning" in after, false, "a new clean result of the same head replaces the old one");
  assert.equal(after.review.agent, "reviewer");
});

test("a release without a verdict records nothing: an old client keeps working", () => {
  const f = fixture();
  good(f.review(7));
  assert.equal(good(f.merge(7)).review_warning, "no_review");
  assert.equal(
    "reviews" in JSON.parse(String(f.store.sql.exec("SELECT body FROM workflow_state").toArray()[0].body)),
    false,
  );
});

test("only the holder of the active review lease records a verdict", () => {
  const f = fixture();
  good(f.run({ op: "enqueue", ...f.id("review", 7), host: "h" }, "reviewer"));
  const lease = good(f.run({ op: "next", ...f.id("review", 7) }, "reviewer"));
  const release = { op: "release", ...f.id("review", 7), lease_id: lease.lease_id, verdict: "clean" };
  assert.equal(code(f.run(release, "author")), "not_holder");
  assert.equal(code(f.run({ ...release, lease_id: "x".repeat(16) }, "reviewer")), "not_holder");
  assert.equal(good(f.merge(7)).review_warning, "no_review");
});

test("a verdict is refused on a merge release, on a review check and with an unknown value", () => {
  const base = { kind: "review", pr: 7, head: HEAD, base: "main", lease_id: "abcdefghijklmnop" };
  assert.equal(parseWorkflow(JSON.stringify({ op: "release", ...base, verdict: "clean" })).ok, true);
  assert.equal(parseWorkflow(JSON.stringify({ op: "release", ...base, verdict: "changes" })).ok, true);
  for (const bad of [
    { op: "release", ...base, verdict: "approved" },
    { op: "release", ...base, verdict: true },
    { op: "release", ...base, kind: "merge", verdict: "clean" },
    { op: "check", ...base, verdict: "clean" },
    { op: "rules", kind: "merge", require_clean_review: "yes", reason: "gate" },
  ])
    assert.equal(parseWorkflow(JSON.stringify(bad)).ok, false, JSON.stringify(bad));
  const rules = { op: "rules", kind: "merge", require_clean_review: true, reason: "gate" };
  assert.equal(parseWorkflow(JSON.stringify(rules)).ok, true);
});

test("only an admin turns on the refusal, and the rule is off by default", () => {
  const f = fixture();
  assert.equal(good(f.run({ op: "list", kind: "merge" })).rules.require_clean_review, undefined);
  for (const role of ["worker", "coordinator", "channel-admin"]) assert.equal(code(f.rule(true, role)), "forbidden");
  assert.equal(good(f.rule(true)).require_clean_review, true);
  assert.equal(good(f.rule(false)).require_clean_review, undefined, "off is the absent default");
});

test("with the rule on, a merge entry without a clean review of its head is refused", () => {
  const f = fixture();
  good(f.rule(true));
  assert.equal(code(f.merge(7)), "review_required");
  good(f.review(7, "changes"));
  assert.equal(code(f.merge(7)), "review_required");
  good(f.review(8, "clean"));
  assert.equal(code(f.merge(8, NEW_HEAD)), "review_required", "a review of a different head does not count");
  assert.equal(good(f.merge(8)).review.verdict, "clean");
  assert.deepEqual(
    f.list().map((e) => e.pr),
    [8],
  );
});

test("with the rule on, next skips an unreviewed entry and check fails closed after a changes verdict", () => {
  const f = fixture();
  good(f.merge(7));
  good(f.review(8, "clean"));
  good(f.merge(8));
  good(f.rule(true));
  const taken = good(f.run({ op: "next", kind: "merge", base: "main" }));
  assert.equal(taken.pr, 8, "the entry queued before the rule has no clean review: it is skipped");
  // A second review of the same head asks for changes while the merge lease is held.
  good(f.review(8, "changes", HEAD, "second-reviewer"));
  const check = { op: "check", ...f.id("merge", 8), lease_id: taken.lease_id };
  assert.equal(code(f.run(check)), "review_required");
  assert.equal(code(f.run({ op: "next", kind: "merge", base: "main" })), "review_required");
  good(f.run({ ...check, op: "release" }));
  assert.equal(code(f.run({ op: "next", kind: "merge", base: "main" })), "review_required", "PR 7 stays unreviewed");
  good(f.rule(false));
  assert.equal(good(f.run({ op: "next", kind: "merge", base: "main" })).pr, 7, "rule off: a warning only");
});

test("a merge release keeps the result: a release is not always a merge, and the same head can queue again", () => {
  const f = fixture();
  good(f.rule(true));
  good(f.review(7, "clean"));
  good(f.merge(7));
  const taken = good(f.run({ op: "next", kind: "merge", base: "main" }));
  // The merge failed on GitHub for an outside reason: the agent releases and queues the same head again.
  good(f.run({ op: "release", ...f.id("merge", 7), lease_id: taken.lease_id }));
  assert.equal(good(f.merge(7)).review.verdict, "clean");
});

test("the channel keeps at most MAX_REVIEWS results, and a result that a queued merge entry needs goes last", () => {
  const f = fixture();
  good(f.review(7, "clean"));
  good(f.merge(7));
  const stored = () => JSON.parse(String(f.store.sql.exec("SELECT body FROM workflow_state").toArray()[0].body));
  for (let pr = 100; pr < 100 + MAX_REVIEWS + 3; pr++) good(f.review(pr, "clean"));
  const reviews = stored().reviews;
  assert.equal(reviews.length, MAX_REVIEWS);
  assert.equal(reviews[0].pr, 7, "the result of the queued merge entry stays");
  // 36 results: the 4 oldest that no merge entry needs (PRs 100 to 103) go.
  assert.equal(reviews[1].pr, 104, "else the oldest results go first");
  assert.equal(f.list()[0].review.verdict, "clean");
});

test("a stored queue state of an older broker, with no review results and no rule, still loads", () => {
  const f = fixture();
  good(f.merge(7));
  const state = JSON.parse(String(f.store.sql.exec("SELECT body FROM workflow_state").toArray()[0].body));
  delete state.reviews;
  delete state.rules.require_clean_review;
  f.store.sql.exec("UPDATE workflow_state SET body = ? WHERE id = 1", JSON.stringify(state));
  assert.equal(f.list()[0].review_warning, "no_review");
  assert.equal(f.desk.snapshot().entries[0].review_warning, "no_review", "the console data has the warning too");
});

test("a merge event body has review_warning and never the review record (docs and code agree, #242)", () => {
  const f = fixture();
  f.review(7, "clean");
  const clean = JSON.parse(f.merge(7).messages.find((m) => m.event === "queue_enqueued").body);
  assert.equal("review" in clean, false, "the event body carries no review record");
  assert.equal("review_warning" in clean, false, "a clean head has no warning");
  const warned = JSON.parse(f.merge(8).messages.find((m) => m.event === "queue_enqueued").body);
  assert.equal(warned.review_warning, "no_review");
  assert.equal("review" in warned, false);
});

test("a queue with only review results, or only the clean-review rule, is not empty for a restore (#242)", () => {
  const f = fixture();
  assert.equal(workflowIsEmpty(f.store), true);
  f.review(7, "clean");
  assert.equal(good(f.run({ op: "list", kind: "merge" })).entries.length, 0, "no queued merge entry is left");
  assert.equal(exportWorkflow(f.store).reviews.length, 1);
  assert.equal(workflowIsEmpty(f.store), false, "a review result is queue state");
  const g = fixture();
  good(g.rule(true));
  assert.equal(workflowIsEmpty(g.store), false, "the rule is queue state");
  good(g.rule(false));
  assert.equal(workflowIsEmpty(g.store), true, "the rule off is the default again");
});

test("a queue with a queue limit that is not the default is not empty for a restore (#247)", () => {
  for (const [key, value, base] of [
    ["review_limit", 5, 2],
    ["host_limit", 3, 1],
    ["agent_limit", 4, 32],
  ]) {
    const f = fixture();
    const limit = (v) => f.run({ op: "rules", kind: "merge", [key]: v, reason: "queue limit" }, "admin-a", "admin");
    good(limit(value));
    assert.equal(workflowIsEmpty(f.store), false, `${key} ${value} is queue state`);
    good(limit(base));
    assert.equal(workflowIsEmpty(f.store), true, `${key} ${base} is the default again`);
  }
});
