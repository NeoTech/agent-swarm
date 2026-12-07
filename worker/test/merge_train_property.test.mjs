// A property test of the merge train of NeoTech/agent-swarm#349: random formation, built, started, result, confirm, land, done, stop and expiry sequences keep the invariants of docs/decisions/349-merge-train.md section 6.1; and the train state goes through a channel snapshot. Local SQLite, seeded random.

import { test } from "node:test";
import assert from "node:assert/strict";
import { prng } from "./support/sqlite.mjs";
import { MIN, sha, trainFixture } from "./support/train.mjs";
import { trainRefusal } from "../dist/train_state.js";
import { queueRefusal } from "../dist/queue_invariants.js";
import { exportWorkflow, parseWorkflowState, restoreWorkflow } from "../dist/backup_workflow.js";

const pick = (rand, list) => list[Math.floor(rand() * list.length)];

function step(f, rand, landedOnce) {
  const live = f.list().trains?.[0];
  const holderAgent = pick(rand, ["merger", "merger", "other"]);
  const roll = rand();
  if (live === undefined || roll < 0.1) return f.next(holderAgent);
  const t = live;
  const cand = t.candidates.at(-1);
  if (roll < 0.3)
    return f.build(t, 1 + Math.floor(rand() * t.members.length), pick(rand, [t.base_head ?? sha(1), sha(2)]));
  if (roll < 0.4 && cand) return f.started(t, cand.commit, 1 + Math.floor(rand() * 3));
  if (roll < 0.6 && cand)
    return f.result(t, pick(rand, t.candidates).commit, 1 + Math.floor(rand() * 3), pick(rand, ["green", "red"]));
  if (roll < 0.65 && cand) return f.confirm(t, cand.commit, cand.run ?? 1);
  if (roll < 0.8 && t.members[0]) {
    const m = t.members[0];
    const answer = f.land(t, m, f.newCommit(), rand() < 0.1 ? { base_moved: true } : {});
    if (answer.status === 200) {
      assert.ok(!landedOnce.has(m.pr), `PR ${m.pr} landed two times`);
      landedOnce.add(m.pr);
    }
    return answer;
  }
  if (roll < 0.85) return f.done(t, t.base_head ?? sha(1), rand() < 0.9);
  if (roll < 0.9)
    return f.stop(
      t,
      pick(rand, ["runner down", `head moved: #${t.members[0]?.pr ?? 1}`, `solo path: #${t.members[0]?.pr ?? 1}`]),
    );
  f.at(f.now() + pick(rand, [MIN, 20 * MIN, 70 * MIN, 130 * MIN]));
  return f.run({ op: "list", kind: "merge" }, "ticker");
}

for (const seed of [1, 2, 3, 4, 5, 6, 7, 8])
  test(`random train sequences keep the invariants (seed ${seed})`, () => {
    const rand = prng(seed);
    const f = trainFixture();
    const prs = [1, 2, 3, 4, 5, 6];
    for (const pr of prs) f.enqueue(pr, rand() < 0.15 ? { solo: true } : {});
    f.trainOn({ train_split: pick(rand, ["bisect", "prefixes"]), train_max: pick(rand, [2, 3, 4]) });
    const landedOnce = new Set();
    for (let i = 0; i < 300; i++) {
      const answer = step(f, rand, landedOnce);
      assert.ok(answer.status < 500, JSON.stringify(answer.body));
      const state = f.stored();
      assert.equal(
        trainRefusal(state.entries, state.train, 4),
        null,
        `step ${i}: ${trainRefusal(state.entries, state.train, 4)}`,
      );
      assert.equal(queueRefusal(state.entries), null);
      for (const t of state.train?.live ?? []) {
        assert.ok(t.expires_at <= t.hard_limit, "the train lease never passes its hard limit");
        for (const m of t.members) assert.ok(!landedOnce.has(m.pr), "a landed PR is never a member again");
      }
      // Each state goes through a snapshot: the restore check accepts each state that the desk can make.
      parseWorkflowState(exportWorkflow(f.store), f.now());
    }
    // The walk reaches the train paths: formation, a gate result and the end of a train.
    const seen = new Set(f.events().map((e) => e.event));
    for (const name of ["train_formed", "train_testing", "train_result"]) assert.ok(seen.has(name), name);
    assert.ok(seen.has("train_landed") || seen.has("train_void") || seen.has("train_stopped"));
  });

test("a live train goes through a snapshot and the restored channel lands it", () => {
  const f = trainFixture();
  for (const pr of [1, 2]) f.enqueue(pr);
  f.trainOn();
  let t = f.next().body.train;
  t = f.ok(f.build(t, 2, sha(1))).train;
  const snapshot = exportWorkflow(f.store);
  assert.equal(snapshot.train.live[0].id, t.id);
  const g = trainFixture();
  restoreWorkflow(g.store, parseWorkflowState(snapshot, f.now()));
  t = g.ok(g.result(t, t.candidates[0].commit, 1, "green")).train;
  assert.equal(g.landAll(t).state, "landed");
  const broken = structuredClone(snapshot);
  broken.entries.find((e) => e.pr === 1).state = "waiting";
  delete broken.entries.find((e) => e.pr === 1).train;
  assert.throws(() => parseWorkflowState(broken, f.now()), /invalid channel backup/);
  const orphan = structuredClone(snapshot);
  delete orphan.train;
  assert.throws(() => parseWorkflowState(orphan, f.now()), /invalid channel backup/);
  const noReview = structuredClone(snapshot);
  delete noReview.rules.require_clean_review;
  assert.throws(() => parseWorkflowState(noReview, f.now()), /invalid channel backup/);
});
