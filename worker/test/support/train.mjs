// Test support for the merge train of NeoTech/agent-swarm#349: a queue desk on local SQLite with a broker clock, clean reviews, and a merger that follows docs/decisions/349-merge-train.md section 8. No GitHub and no Cloudflare account.

import assert from "node:assert/strict";
import { AuditLog } from "../../dist/audit.js";
import { MessageLog } from "../../dist/log.js";
import { WorkflowDesk } from "../../dist/workflow_desk.js";
import { parseWorkflow } from "../../dist/workflow_rules.js";
import { storage } from "./sqlite.mjs";

export const T0 = Date.UTC(2026, 11, 6, 9);
export const CHANNEL = "example/repo";
export const MIN = 60_000;
/** A 40-digit lowercase hex head for a PR, and a commit for a name. */
export const headOf = (pr) => pr.toString(16).padStart(40, "a");
export const sha = (n) => n.toString(16).padStart(40, "0");
const caller = (agent, role) => ({ agent, role, actor: `${agent} (${role})`, limits: null, token: null });

export function trainFixture() {
  const store = storage();
  const log = new MessageLog(store);
  const audit = new AuditLog(store);
  const desk = new WorkflowDesk(store, log, audit);
  let now = T0;
  let commits = 100;
  /** One queue command, parsed as the route parses it: a bad field fails here as a 400 does there. */
  const run = (input, agent = "merger", role = "worker", coordinates = false) => {
    const parsed = parseWorkflow(JSON.stringify(input));
    if (!parsed.ok) return { status: 400, body: { error: { code: "bad_request" } }, messages: [] };
    return desk.run(CHANNEL, parsed.value, caller(agent, role), now, false, 0, coordinates);
  };
  const ok = (answer) => {
    assert.ok(answer.status < 300, JSON.stringify(answer.body));
    return answer.body;
  };
  const admin = (input) => run(input, "boss", "admin");
  const ci = (input) => run(input, "ci-main", "ci-reporter");
  const id = (kind, pr, head = headOf(pr)) => ({ kind, pr, head, base: "main" });
  const review = (pr, head = headOf(pr)) => {
    ok(run({ op: "enqueue", ...id("review", pr, head), host: "host1" }, "reviewer"));
    const lease = ok(run({ op: "next", ...id("review", pr, head) }, "reviewer"));
    ok(run({ op: "release", ...id("review", pr, head), lease_id: lease.lease_id, verdict: "clean" }, "reviewer"));
  };
  /** Enqueue a reviewed merge entry of `pr` for the agent `author-<pr>`. */
  const enqueue = (pr, extra = {}) => {
    review(pr);
    return ok(run({ op: "enqueue", ...id("merge", pr), ...extra }, `author-${pr}`));
  };
  const rules = (extra) => admin({ op: "rules", kind: "merge", reason: "train test", ...extra });
  const trainOn = (extra = {}) => ok(rules({ require_clean_review: true, train: true, ...extra }));
  const list = () => ok(run({ op: "list", kind: "merge" }));
  const next = (agent = "merger") => run({ op: "next", kind: "merge", base: "main" }, agent);
  const events = (name) =>
    log
      .replay(0, 5000, now)
      .messages.filter((m) => name === undefined || m.event === name)
      .map((m) => ({ ...JSON.parse(m.body), to: m.to, event: m.event }));
  const stored = () =>
    JSON.parse(String(store.sql.exec("SELECT body FROM workflow_state WHERE id = 1").toArray()[0].body));
  const write = (state) => store.sql.exec("UPDATE workflow_state SET body = ? WHERE id = 1", JSON.stringify(state));
  const lease = (t) => ({ base: "main", train: t.id, lease_id: t.lease_id });
  const newCommit = () => sha(++commits);
  /** The holder builds a candidate of the first `count` members on the train base (or `main_head`). */
  const build = (t, count, baseHead = t.base_head ?? sha(1)) =>
    run({
      op: "train_built",
      kind: "merge",
      ...lease(t),
      base_head: baseHead,
      candidate: newCommit(),
      prs: t.members.slice(0, count).map((m) => m.pr),
    });
  const started = (t, candidate, runNo) =>
    ci({ op: "train_started", kind: "merge", base: "main", train: t.id, candidate, run: runNo });
  const result = (t, candidate, runNo, res) =>
    ci({ op: "train_result", kind: "merge", base: "main", train: t.id, candidate, run: runNo, result: res });
  const confirm = (t, candidate, runNo) =>
    run({ op: "train_confirm", kind: "merge", ...lease(t), candidate, run: runNo });
  const check = (t, m) => run({ op: "check", kind: "merge", ...lease(t), pr: m.pr, head: m.head });
  const land = (t, m, mainHead, extra = {}) =>
    run({ op: "train_land", kind: "merge", ...lease(t), pr: m.pr, head: m.head, main_head: mainHead, ...extra });
  const done = (t, mainHead, treeMatch = true) =>
    run({ op: "train_done", kind: "merge", ...lease(t), main_head: mainHead, tree_match: treeMatch });
  const stop = (t, reason, withLease = true) =>
    run({
      op: "train_stop",
      kind: "merge",
      base: "main",
      train: t.id,
      reason,
      ...(withLease ? { lease_id: t.lease_id } : {}),
    });
  /** Land the landing set of a green train and end the set. Answers the train after `train_done`. */
  const landAll = (t) => {
    let train = t;
    let head = train.base_head;
    for (const m of train.members.slice(0, train.landing)) {
      ok(check(train, m));
      head = newCommit();
      train = ok(land(train, m, head)).train;
    }
    return ok(done(train, head)).train;
  };
  return {
    store,
    log,
    desk,
    audit,
    run,
    ok,
    admin,
    ci,
    id,
    review,
    enqueue,
    rules,
    trainOn,
    list,
    next,
    events,
    stored,
    write,
    lease,
    build,
    started,
    result,
    confirm,
    check,
    land,
    done,
    stop,
    landAll,
    newCommit,
    at: (t) => (now = t),
    now: () => now,
  };
}
