// The checks on the report of the red main bisect demo (NeoTech/agent-swarm#367, docs/protocol.md section 20.2): the same checks for the offline test and for the run on GitHub.

import assert from "node:assert/strict";
import { GATE, POST_MERGE } from "./demo.mjs";

/** Fail when one call of `calls` is not there. A call is one line: the words of `gh`. */
function called(calls, what, wanted) {
  assert.ok(calls.includes(wanted), `${what}: no call "${wanted}" in\n${calls.join("\n")}`);
}

/** The bisect with the rule off, and the second bisect: no new gate run, message or comment. */
function checkQuiet({ off, first, second }) {
  assert.match(off.output, /red main bisect is off/);
  assert.deepEqual(off.calls, [], "the rule off makes no GitHub call");
  assert.equal(off.new_gate_runs, 0);
  assert.deepEqual(off.new_messages, []);
  for (const list of Object.values(off.comments)) assert.deepEqual(list, []);
  assert.deepEqual(second.gates, first.gates, "the second bisect uses the gate runs again");
  assert.equal(second.new_gate_runs, 0);
  // The run list of GitHub can be late, so the calls are checked too.
  assert.ok(second.calls.length > 0, "the recorder saw the second bisect");
  assert.deepEqual(second.calls.filter((c) => c.includes("-X POST")), [], "the second bisect only reads GitHub");
  assert.deepEqual(second.new_messages, [], "the broker keeps each message one time");
  assert.deepEqual(second.comments, first.comments, "no second comment");
}

/** The real reads and the dispatch of section 20.2, as the recorder saw them. */
function checkCalls(repo, { good, prs, first }) {
  const bad = prs.at(-1).merge;
  const runs = (workflow, query) => `api repos/${repo}/actions/workflows/${workflow}/runs?${query}`;
  called(first.calls, "red check", runs(POST_MERGE, `head_sha=${bad}&event=push&status=failure&per_page=1`));
  called(first.calls, "last green", runs(POST_MERGE, "branch=main&event=push&status=success&per_page=1"));
  called(first.calls, "compare page", `api repos/${repo}/compare/${good}...${bad}?per_page=250`);
  called(first.calls, "gate run list", runs(GATE, "event=workflow_dispatch&branch=main&per_page=100"));
  const dispatch = `api -X POST repos/${repo}/actions/workflows/${GATE}/dispatches -f ref=main -f inputs[ref]=`;
  assert.deepEqual(
    first.calls.filter((c) => c.includes("/dispatches")),
    first.gates.map((g) => dispatch + g.sha),
    "one dispatch for each tested commit, with the commit in inputs[ref]",
  );
  assert.equal(first.new_gate_runs, first.gates.length);
}

/** Check the full report. Throws an AssertionError at the first difference. */
export function checkReport({ repo, phases: [culprit, smoke] }) {
  for (const phase of [culprit, smoke]) {
    assert.equal(phase.post_merge.result, "red");
    const merges = `${phase.prs.length} merges after the green ${phase.good}`;
    assert.ok(phase.first.output.includes(merges), `the last green commit is the start commit: ${phase.first.output}`);
    checkQuiet(phase);
    checkCalls(repo, phase);
  }

  // Seven merges with the third red: the order of docs/decisions/353-red-main-bisect.md is 3, 1, 2.
  const order = ({ prs, first }) => first.gates.map((g) => [prs.findIndex((p) => p.merge === g.sha) + 1, g.state]);
  assert.deepEqual(order(culprit), [[3, "red"], [1, "green"], [2, "green"]]);
  const red = culprit.prs[2];
  const report = `the first red merge of main is ${red.merge} (PR #${red.pr})`;
  const marker = `<!-- coor-bisect ${red.merge} ${culprit.prs.at(-1).merge} -->`;
  for (const p of culprit.prs) {
    const bodies = culprit.first.comments[p.pr].map((c) => c.body);
    assert.equal(bodies.length, p === red ? 1 : 0, `comments of PR #${p.pr}`);
    if (p === red) {
      assert.equal(bodies[0].split(/\r?\n/)[0], marker);
      assert.ok(bodies[0].includes(report), bodies[0]);
    }
  }
  assert.deepEqual(culprit.first.new_messages.map((m) => m.to), [red.agent, "all"]);
  for (const m of culprit.first.new_messages) assert.ok(m.body.includes(report), m.body);

  // A red result that only the post-merge workflow sees: the gate is green on the red head too, and no PR is blamed.
  assert.deepEqual(order(smoke), [[1, "green"], [2, "green"]]);
  for (const list of Object.values(smoke.first.comments)) assert.deepEqual(list, [], "no PR is blamed");
  assert.deepEqual(smoke.first.new_messages.map((m) => m.to), ["all"]);
  assert.match(smoke.first.new_messages[0].body, /the gate does not reproduce the red result of main/);
}
