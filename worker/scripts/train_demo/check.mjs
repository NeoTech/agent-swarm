// The check of the merge train demo report (NeoTech/agent-swarm#349, docs/decisions/349-merge-train.md section 13, stage 3): a demo that ran to its end but landed nothing is a failure. Used by the command, the offline test and the integration test.

import { queued } from "./merger.mjs";

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

/** What the check reads of one train: its members, its gate runs, its landings, its tree checks and its end. */
const shown = (t) => ({
  members: t.members,
  runs: t.gate_runs.map((r) => [r.prs, r.result]),
  landed: t.landed,
  tree_match: t.tree_match,
  end: t.end,
});
const landing = (members, runs, landed) => ({ members, runs, landed, tree_match: [true], end: "landed" });

/** Each difference between `report` (the answer of runDemo) and the result that stage 3 must show; empty when it passes. */
export function reportProblems(report) {
  const problems = [];
  const expect = (what, actual, wanted) => {
    if (!same(actual, wanted)) problems.push(`${what}: ${JSON.stringify(actual)}, not ${JSON.stringify(wanted)}`);
  };
  const [green, red] = report.phases;

  // Phase 1: one train of three, one gate run, three landings in order, and main has the tested tree.
  const all = green.prs.map((p) => p.pr);
  expect("green: the trains", green.trains.map(shown), [landing(all, [[all, "green"]], all)]);

  // Phase 2: the bisect names the red PR; the PR before it lands, the PR after it lands in a new train of one.
  const [first, bad, last] = red.prs.map((p) => p.pr);
  const split = [[[first, bad, last], "red"], [[first, bad], "red"], [[first], "green"]];
  expect("red: the trains", red.trains.map(shown), [
    landing([first, bad, last], split, [first]),
    landing([last], [[[last], "green"]], [last]),
  ]);

  const landed = [...all, first, last];
  for (const phase of [green, red]) {
    if (!Array.isArray(phase.queue?.entries)) problems.push(`${phase.name}: the report has no merge queue list`);
    else expect(`${phase.name}: the merge queue at the end`, queued(phase.queue, "main"), []);
    for (const p of phase.prs) expect(`${p.file} is on main`, report.main_files.includes(p.file), landed.includes(p.pr));
  }
  return problems;
}

/** Throw when the report does not show the result of stage 3. */
export function checkReport(report) {
  const problems = reportProblems(report);
  if (problems.length > 0) throw new Error(`the report does not show the expected result:\n- ${problems.join("\n- ")}`);
}
