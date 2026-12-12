// The check of the merge train demo report (NeoTech/agent-swarm#349, docs/decisions/349-merge-train.md section 13, stage 3): a demo that ran to its end but landed nothing is a failure. Used by the command, the offline test and the integration test.

import { queued } from "./merger.mjs";

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

/** Each difference between `report` (the answer of runDemo) and the result that stage 3 must show; empty when it passes. */
export function reportProblems(report) {
  const problems = [];
  const expect = (what, actual, wanted) => {
    if (!same(actual, wanted)) problems.push(`${what}: ${JSON.stringify(actual)}, not ${JSON.stringify(wanted)}`);
  };
  const [green, red] = report.phases;
  const runs = (phase) => phase.trains.flatMap((t) => t.gate_runs).map((r) => [r.prs, r.result]);
  const landed = (phase) => phase.trains.flatMap((t) => t.landed);
  const trees = (phase) => phase.trains.map((t) => t.tree_match);
  const ends = (phase) => phase.trains.map((t) => t.end);

  // Phase 1: one train of three, one gate run, three landings in order, and main has the tested tree.
  const all = green.prs.map((p) => p.pr);
  expect("green: the members of each train", green.trains.map((t) => t.members), [all]);
  expect("green: the gate runs", runs(green), [[all, "green"]]);
  expect("green: the landed PRs", landed(green), all);
  expect("green: tree_match of each train", trees(green), [[true]]);
  expect("green: the end of each train", ends(green), ["landed"]);

  // Phase 2: the bisect names the red PR; the PR before it lands, the PR after it lands in a new train.
  const [first, bad, last] = red.prs.map((p) => p.pr);
  const split = [[[first, bad, last], "red"], [[first, bad], "red"], [[first], "green"], [[last], "green"]];
  expect("red: the gate runs", runs(red), split);
  expect("red: the landed PRs", landed(red), [first, last]);
  expect("red: tree_match of each train", trees(red), [[true], [true]]);
  expect("red: the end of each train", ends(red), ["landed", "landed"]);

  for (const phase of [green, red]) {
    expect(`${phase.name}: the merge queue at the end`, queued(phase.queue, "main"), []);
    for (const p of phase.prs)
      expect(`${p.file} is on main`, report.main_files.includes(p.file), landed(phase).includes(p.pr));
  }
  return problems;
}

/** Throw when the report does not show the result of stage 3. */
export function checkReport(report) {
  const problems = reportProblems(report);
  if (problems.length > 0) throw new Error(`the report does not show the expected result:\n- ${problems.join("\n- ")}`);
}
