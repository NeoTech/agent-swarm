// Unit tests of the merger logic of the merge train demo (NeoTech/agent-swarm#349, docs/decisions/349-merge-train.md sections 7 and 8, step 4): the bisect size, the tested candidate, the run name and the read of a run at GitHub. No network, no broker.

import { test } from "node:test";
import assert from "node:assert/strict";
import { checkRun, resultOf, runTitle } from "../scripts/train_demo/gate.mjs";
import { nextSize, testedCandidate } from "../scripts/train_demo/merger.mjs";

const BASE = "b".repeat(40);
const member = (pr) => ({ pr, head: String(pr).padStart(40, "a") });
const cand = (n, prs, result, extra = {}) => ({ n, commit: String(n).padStart(40, "c"), prs, base_head: BASE, result, run: 100 + n, ...extra });
const train = (state, members, candidates = [], extra = {}) => ({ id: 7, state, base_head: BASE, members: members.map(member), candidates, ...extra });

test("nextSize: building takes all members; bisect halves the range between green and red", () => {
  assert.equal(nextSize(train("building", [1, 2, 3])), 3);
  assert.equal(nextSize(train("split", [1, 2, 3], [cand(1, [1, 2, 3], "red")])), 2);
  assert.equal(nextSize(train("split", [1, 2, 3, 4], [cand(1, [1, 2, 3, 4], "red")])), 2);
  assert.equal(nextSize(train("split", [1, 2, 3], [cand(1, [1, 2, 3], "red"), cand(2, [1, 2], "red")])), 1);
  const eight = [1, 2, 3, 4, 5, 6, 7, 8];
  assert.equal(nextSize(train("split", eight, [cand(1, eight, "red"), cand(2, [1, 2, 3, 4], "green")])), 6);
});

test("nextSize: a candidate of an older train base does not count; no gap to split is an error", () => {
  const old = cand(1, [1, 2], "green", { base_head: "d".repeat(40) });
  assert.equal(nextSize(train("split", [1, 2, 3, 4], [old, cand(2, [1, 2, 3, 4], "red")])), 2);
  assert.throws(() => nextSize(train("split", [1, 2], [cand(1, [1], "green"), cand(2, [1, 2], "red")])), /no candidate/);
});

test("testedCandidate: the green candidate of the train base with exactly the landing set", () => {
  const full = cand(1, [1, 2, 3], "red");
  const half = cand(2, [1, 2], "green");
  assert.equal(testedCandidate(train("green", [1, 2, 3], [full, half], { landing: 2 })), half);
  assert.equal(testedCandidate(train("green", [1, 2, 3], [full, half], { landing: 3 })), undefined);
  const elsewhere = cand(3, [1, 2], "green", { base_head: "e".repeat(40) });
  assert.equal(testedCandidate(train("green", [1, 2, 3], [elsewhere], { landing: 2 })), undefined);
});

test("the run name and the result of a conclusion", () => {
  assert.equal(runTitle(4, "f".repeat(40)), `train 4 candidate ${"f".repeat(40)}`);
  assert.equal(resultOf("success"), "green");
  for (const c of ["failure", "cancelled", "timed_out", "skipped", null]) assert.equal(resultOf(c), "red");
});

/** A gh stand-in that answers one run. */
const ghWith = (run) => {
  const gh = async () => JSON.stringify(run);
  gh.json = async () => run;
  return gh;
};

test("checkRun: a broker result is used only when the run at GitHub is the same run of the same candidate", async () => {
  const c = cand(1, [1], "red");
  const real = { databaseId: c.run, displayTitle: runTitle(7, c.commit), status: "completed", conclusion: "failure" };
  assert.equal(await checkRun(ghWith(real), 7, c), real);
  await assert.rejects(checkRun(ghWith({ ...real, conclusion: "success" }), 7, c), /broker has red/);
  await assert.rejects(checkRun(ghWith({ ...real, displayTitle: runTitle(8, c.commit) }), 7, c), /not the gate run/);
  await assert.rejects(checkRun(ghWith({ ...real, status: "in_progress" }), 7, c), /did not end/);
  await assert.rejects(checkRun(ghWith(real), 7, { ...c, result: undefined }), /no result/);
});
