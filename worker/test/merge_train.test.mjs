// The merge train of NeoTech/agent-swarm#349 (docs/decisions/349-merge-train.md): the green path, the split on red, the partial landing and the train base, on the queue desk with local SQLite and a broker clock. No GitHub and no Cloudflare account.

import { test } from "node:test";
import assert from "node:assert/strict";
import { headOf, sha, trainFixture } from "./support/train.mjs";

test("a train of three lands on one gate run: green path", () => {
  const f = trainFixture();
  for (const pr of [11, 12, 13]) f.enqueue(pr);
  f.trainOn();
  const formed = f.next();
  assert.equal(formed.status, 201, JSON.stringify(formed.body));
  let t = formed.body.train;
  assert.deepEqual(
    t.members.map((m) => m.pr),
    [11, 12, 13],
  );
  assert.equal(t.state, "building");
  assert.equal(f.next().status, 200, "a retry by the holder answers the same train");
  assert.equal(f.next().body.train.id, t.id);
  const built = f.ok(f.build(t, 3, sha(1)));
  t = built.train;
  assert.equal(t.state, "testing");
  assert.equal(t.base_head, sha(1), "the first train_built stores the train base");
  const cand = t.candidates[0].commit;
  f.ok(f.started(t, cand, 900));
  t = f.ok(f.result(t, cand, 900, "green")).train;
  assert.equal(t.state, "green");
  assert.equal(t.landing, 3);
  const ended = f.landAll(t);
  assert.equal(ended.state, "landed");
  assert.deepEqual(ended.landed, [11, 12, 13]);
  assert.deepEqual(
    f.list().entries.filter((e) => e.kind === "merge"),
    [],
    "each member left the queue",
  );
  assert.deepEqual(f.list().trains, [], "the train ended");
  assert.equal(f.events("train_result").length, 1, "one gate run");
  assert.equal(f.events("train_landed").length, 1);
  assert.equal(f.events("train_untested").length, 0);
  assert.deepEqual(
    f
      .events("queue_released")
      .filter((e) => e.kind === "merge")
      .map((e) => e.to),
    ["author-11", "author-12", "author-13"],
  );
});

/**
 * A merger that follows section 7 with `bisect`: build all the members, split a red set in halves, land a tested
 * prefix, confirm each red run at GitHub. `fails` names the PRs whose gate is red. Answers the PRs that landed and
 * the number of gate runs.
 */
function bisectDrive(f, fails) {
  let runs = 0;
  let mainHead = sha(1);
  for (let round = 0; round < 40; round++) {
    const taken = f.next();
    if (taken.status === 409) break;
    let t = taken.body.train;
    if (t.state === "green" || t.state === "landing") {
      f.landAll(t);
      continue;
    }
    const red = t.candidates.filter((c) => c.result === "red" && c.base_head === t.base_head);
    const count =
      t.state === "split" ? Math.max(1, Math.floor(Math.min(...red.map((c) => c.prs.length)) / 2)) : t.members.length;
    t = f.ok(f.build(t, count, t.base_head ?? mainHead)).train;
    const cand = t.candidates.at(-1);
    const res = cand.prs.some((pr) => fails.includes(pr)) ? "red" : "green";
    runs += 1;
    f.ok(f.started(t, cand.commit, runs));
    t = f.ok(f.result(t, cand.commit, runs, res)).train;
    if (t.state === "red") t = f.ok(f.confirm(t, cand.commit, runs)).train;
    if (t.state === "green") {
      t = f.landAll(t);
      mainHead = t.base_head;
    }
  }
  const landed = f
    .events("queue_released")
    .filter((e) => e.kind === "merge")
    .map((e) => e.pr);
  return { landed, runs };
}

for (const failing of [21, 22, 23, 24])
  test(`bisect: a red train of four removes only PR ${failing} and lands the others`, () => {
    const f = trainFixture();
    for (const pr of [21, 22, 23, 24]) f.enqueue(pr);
    f.trainOn();
    const { landed, runs } = bisectDrive(f, [failing]);
    assert.deepEqual(
      landed,
      [21, 22, 23, 24].filter((pr) => pr !== failing),
      "the good PRs land in queue order",
    );
    const removed = f.events("train_removed");
    assert.deepEqual(
      removed.map((e) => [e.pr, e.to]),
      [[failing, `author-${failing}`]],
      "the author is told",
    );
    assert.ok(runs <= 5, `at most five gate runs, got ${runs}`);
    assert.deepEqual(
      f.list().entries.filter((e) => e.kind === "merge"),
      [],
    );
  });

test("bisect with a green train needs one run; a train with each PR red removes each one", () => {
  const green = trainFixture();
  for (const pr of [1, 2, 3, 4]) green.enqueue(pr);
  green.trainOn();
  assert.deepEqual(bisectDrive(green, []), { landed: [1, 2, 3, 4], runs: 1 });
  const red = trainFixture();
  for (const pr of [1, 2]) red.enqueue(pr);
  red.trainOn();
  assert.deepEqual(bisectDrive(red, [1, 2]).landed, []);
  assert.deepEqual(
    red
      .events("train_removed")
      .map((e) => e.pr)
      .sort(),
    [1, 2],
  );
});

test("partial landing: A and B land as a tested prefix, the base advances, C lands, D is left", () => {
  const f = trainFixture();
  for (const pr of [31, 32, 33, 34]) f.enqueue(pr);
  f.trainOn();
  let t = f.next().body.train;
  t = f.ok(f.build(t, 4, sha(1))).train;
  const full = t.candidates[0].commit;
  t = f.ok(f.result(t, full, 1, "red")).train;
  assert.equal(t.state, "red", "a red result waits for the holder to read the run at GitHub");
  assert.equal(f.events("train_removed").length, 0, "a red message alone removes no PR");
  t = f.ok(f.confirm(t, full, 1)).train;
  assert.equal(t.state, "split");
  t = f.ok(f.build(t, 2)).train;
  const half = t.candidates.at(-1).commit;
  t = f.ok(f.result(t, half, 2, "green")).train;
  assert.equal(t.state, "green");
  assert.equal(t.landing, 2, "the green half is a tested prefix");
  const mergeA = sha(501),
    mergeB = sha(502);
  t = f.ok(f.land(t, t.members[0], mergeA)).train;
  assert.equal(t.base_head, mergeA, "the train base advances with each land");
  assert.equal(f.build(t, 1, mergeA).body.error.code, "train_state", "no build in the middle of a landing");
  t = f.ok(f.land(t, t.members[0], mergeB)).train;
  t = f.ok(f.done(t, mergeB)).train;
  assert.equal(t.state, "building");
  assert.deepEqual(
    t.members.map((m) => m.pr),
    [33, 34],
  );
  assert.deepEqual(t.candidates, [], "the candidates of the old base are gone");
  const stale = f.build(t, 1, sha(1));
  assert.deepEqual([stale.status, stale.body.error.code], [409, "stale_base"]);
  t = f.ok(f.build(t, 1, mergeB)).train;
  const c = t.candidates.at(-1).commit;
  t = f.ok(f.result(t, c, 3, "green")).train;
  assert.equal(t.landing, 1);
  t = f.landAll(t);
  assert.equal(t.state, "building");
  assert.deepEqual(
    t.members.map((m) => m.pr),
    [34],
    "D is left",
  );
  assert.deepEqual(t.landed, [31, 32, 33]);
});

test("the first train_built stores the train base; a later one with a different base_head gets stale_base", () => {
  const f = trainFixture();
  for (const pr of [41, 42]) f.enqueue(pr);
  f.trainOn();
  let t = f.next().body.train;
  t = f.ok(f.build(t, 2, sha(7))).train;
  t = f.ok(f.result(t, t.candidates[0].commit, 1, "red")).train;
  t = f.ok(f.confirm(t, t.candidates[0].commit, 1)).train;
  const moved = f.build(t, 1, sha(8));
  assert.deepEqual([moved.status, moved.body.error.code], [409, "stale_base"]);
  assert.equal(f.ok(f.build(t, 1, sha(7))).train.base_head, sha(7));
  const notPrefix = f.run({
    op: "train_built",
    kind: "merge",
    ...f.lease(t),
    base_head: sha(7),
    candidate: sha(9),
    prs: [42],
  });
  assert.equal(notPrefix.status, 409, "testing with bisect takes no second candidate");
});

test("prefixes: a deciding result closes each other open candidate; a late report of one gets stale_result", () => {
  const f = trainFixture();
  for (const pr of [51, 52, 53]) f.enqueue(pr);
  f.trainOn({ train_split: "prefixes" });
  let t = f.next().body.train;
  for (const count of [1, 2, 3]) t = f.ok(f.build(t, count, sha(1))).train;
  assert.equal(t.candidates.filter((c) => c.open).length, 3, "prefixes runs each prefix in parallel");
  const [a, ab, abc] = t.candidates.map((c) => c.commit);
  f.ok(f.started(t, ab, 2));
  t = f.ok(f.result(t, abc, 3, "red")).train;
  assert.equal(t.state, "testing", "a result that does not decide keeps the state");
  t = f.ok(f.result(t, a, 1, "green")).train;
  assert.equal(t.state, "testing", "A green and ABC red: AB can still name the failing PR");
  t = f.ok(f.result(t, ab, 2, "red")).train;
  assert.equal(t.state, "red");
  t = f.ok(f.confirm(t, ab, 2)).train;
  assert.equal(t.state, "red", "the removal of B also rests on the green A: the holder confirms it too");
  t = f.ok(f.confirm(t, a, 1)).train;
  assert.equal(t.state, "green");
  assert.deepEqual(
    t.members.map((m) => m.pr),
    [51],
    "B leaves; C goes back to waiting",
  );
  assert.deepEqual(
    f.events("train_removed").map((e) => e.pr),
    [52],
  );
  assert.equal(f.list().entries.find((e) => e.pr === 53).state, "waiting");

  const g = trainFixture();
  for (const pr of [61, 62, 63]) g.enqueue(pr);
  g.trainOn({ train_split: "prefixes" });
  let u = g.next().body.train;
  for (const count of [1, 2, 3]) u = g.ok(g.build(u, count, sha(1))).train;
  const [x, xy, xyz] = u.candidates.map((c) => c.commit);
  u = g.ok(g.result(u, x, 1, "red")).train;
  assert.equal(u.state, "red");
  assert.ok(
    u.candidates.every((c) => !c.open),
    "leaving testing closes each open candidate",
  );
  const lateStart = g.started(u, xy, 2);
  assert.deepEqual([lateStart.status, lateStart.body.error.code], [409, "stale_result"]);
  const lateResult = g.result(u, xyz, 3, "green");
  assert.deepEqual([lateResult.status, lateResult.body.error.code], [409, "stale_result"]);
});

test("a duplicated result changes nothing; an older run or an unknown candidate gets stale_result", () => {
  const f = trainFixture();
  f.enqueue(71);
  f.enqueue(72);
  f.trainOn();
  let t = f.next().body.train;
  t = f.ok(f.build(t, 2, sha(1))).train;
  const c = t.candidates[0].commit;
  f.ok(f.started(t, c, 5));
  assert.equal(f.started(t, c, 5).status, 200, "the same start again changes nothing");
  assert.equal(f.started(t, c, 4).body.error.code, "stale_result");
  assert.equal(f.result(t, c, 4, "green").body.error.code, "stale_result", "an older run");
  t = f.ok(f.result(t, c, 5, "green")).train;
  const before = f.events().length;
  assert.equal(f.result(t, c, 5, "green").status, 200);
  assert.equal(f.events().length, before, "no event for the same result again");
  assert.equal(f.result(t, c, 5, "red").body.error.code, "stale_result");
  assert.equal(f.result(t, sha(999), 5, "green").body.error.code, "stale_result");
  assert.equal(f.result({ ...t, id: t.id + 1 }, c, 5, "green").body.error.code, "stale_result");
});

test("train_started: a closed candidate is stale before the state is checked; outside testing it is train_state", () => {
  const f = trainFixture();
  f.enqueue(81);
  f.trainOn();
  let t = f.next().body.train;
  t = f.ok(f.build(t, 1, sha(1))).train;
  const c = t.candidates[0].commit;
  t = f.ok(f.result(t, c, 1, "green")).train;
  assert.equal(t.state, "green");
  assert.equal(f.started(t, c, 1).body.error.code, "stale_result", "the candidate check comes first");
  // An open candidate outside `testing` cannot happen through the operations; force it to pin the check order.
  const state = f.stored();
  state.train.live[0].candidates[0].open = true;
  delete state.train.live[0].candidates[0].result;
  delete state.train.live[0].candidates[0].run;
  f.write(state);
  assert.equal(f.started(t, c, 1).body.error.code, "train_state");
});

test("the holder lands only the next member, in order, with check before each merge", () => {
  const f = trainFixture();
  for (const pr of [91, 92]) f.enqueue(pr);
  f.trainOn();
  let t = f.next().body.train;
  t = f.ok(f.build(t, 2, sha(1))).train;
  t = f.ok(f.result(t, t.candidates[0].commit, 1, "green")).train;
  assert.equal(f.land(t, t.members[1], sha(600)).body.error.code, "train_state", "not out of order");
  assert.equal(f.check(t, t.members[1]).body.error.code, "not_holder");
  const other = f.run(
    { op: "train_land", kind: "merge", ...f.lease(t), pr: 91, head: headOf(91), main_head: sha(600) },
    "intruder",
  );
  assert.equal(other.body.error.code, "not_holder");
  assert.equal(f.ok(f.check(t, t.members[0])).train.id, t.id);
  t = f.ok(f.land(t, t.members[0], sha(600))).train;
  assert.equal(f.done(t, sha(600)).body.error.code, "train_state", "done only after the last land of the set");
  t = f.ok(f.land(t, t.members[0], sha(601))).train;
  assert.equal(f.done(t, sha(600)).body.error.code, "stale_base", "main_head is the merge commit of the last land");
  assert.equal(f.ok(f.done(t, sha(601), false)).train.state, "landed");
  assert.equal(f.events("train_untested").length, 1, "a tree that differs from the tested tree is visible");
});

test("a forged green below a confirmed red removes no PR until the holder confirms the green (review of PR 371)", () => {
  const f = trainFixture();
  for (const pr of [5, 6]) f.enqueue(pr);
  f.trainOn();
  let t = f.next().body.train;
  t = f.ok(f.build(t, 2, sha(1))).train;
  const full = t.candidates[0].commit;
  t = f.ok(f.result(t, full, 1, "red")).train;
  t = f.ok(f.confirm(t, full, 1)).train;
  t = f.ok(f.build(t, 1)).train;
  const half = t.candidates.at(-1).commit;
  t = f.ok(f.result(t, half, 2, "green")).train;
  assert.equal(t.state, "red", "a green from the ci-reporter token alone does not remove #6");
  assert.equal(f.events("train_removed").length, 0);
  assert.equal(f.confirm(t, half, 3).body.error.code, "stale_result", "the holder confirms the exact run");
  t = f.ok(f.confirm(t, half, 2)).train;
  assert.equal(t.state, "green");
  assert.deepEqual(
    f.events("train_removed").map((e) => e.pr),
    [6],
  );
});
