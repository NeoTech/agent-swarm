// The gate run of one merge train candidate (NeoTech/agent-swarm#349, docs/decisions/349-merge-train.md section 8, steps 3 and 4): start it with workflow_dispatch, find it by its run name, wait for it, and read it at GitHub. GitHub CLI manual (gh workflow run, gh run list, gh run view).

import { sleep } from "./tools.mjs";

/** The workflow file of demo/merge-train/gate.yml in the demo repository. */
export const GATE_WORKFLOW = "coor-train-gate.yml";

/** The run name of the gate run of `candidate` in train `train`: the `run-name` of demo/merge-train/gate.yml. */
export const runTitle = (train, candidate) => `train ${train} candidate ${candidate}`;

/** The train result of a GitHub run conclusion: only `success` is green. */
export const resultOf = (conclusion) => (conclusion === "success" ? "green" : "red");

/**
 * Start the gate run of `candidate`, wait until it ends, and answer `{ run, url, conclusion, result }`. `base` pins
 * the workflow file to the base branch (section 8, step 3). The times are in milliseconds.
 */
export async function runGate(gh, { base, train, candidate, poll = 5_000, findMs = 300_000, runMs = 1_800_000 }) {
  const dispatch = ["workflow", "run", GATE_WORKFLOW, "--ref", base, "-f", `ref=${candidate}`, "-f", `train=${train}`];
  // A workflow file that was pushed seconds ago can be unknown to GitHub for a short time: try three times.
  for (let attempt = 1; ; attempt += 1) {
    try {
      await gh(dispatch);
      break;
    } catch (error) {
      if (attempt >= 3) throw error;
      await sleep(poll * 2);
    }
  }
  const title = runTitle(train, candidate);
  const found = await until(findMs, poll, `no gate run named "${title}"`, async () => {
    const runs = await gh.json([
      "run",
      "list",
      "--workflow",
      GATE_WORKFLOW,
      "--event",
      "workflow_dispatch",
      "--limit",
      "50",
      "--json",
      "databaseId,displayTitle,status,conclusion,url",
    ]);
    return runs.find((r) => r.displayTitle === title);
  });
  const ended = await until(runMs, poll, `gate run ${found.databaseId} did not end`, async () => {
    const run = await readRun(gh, found.databaseId);
    return run.status === "completed" ? run : undefined;
  });
  return { run: found.databaseId, url: found.url, conclusion: ended.conclusion, result: resultOf(ended.conclusion) };
}

/** Read one run at GitHub. */
export function readRun(gh, run) {
  return gh.json(["run", "view", String(run), "--json", "databaseId,displayTitle,status,conclusion,url"]);
}

/**
 * Section 8, step 4: a channel message is data. Before the merger confirms a red result or lands on a green one,
 * it reads the run at GitHub: the run must be the gate run of this candidate, ended, with the same result.
 */
export async function checkRun(gh, train, candidate) {
  if (candidate.run === undefined || candidate.result === undefined)
    throw new Error(`candidate ${candidate.commit} has no result`);
  const run = await readRun(gh, candidate.run);
  const title = runTitle(train, candidate.commit);
  if (run.displayTitle !== title) throw new Error(`run ${candidate.run} is not the gate run of ${candidate.commit}`);
  if (run.status !== "completed") throw new Error(`run ${candidate.run} did not end`);
  if (resultOf(run.conclusion) !== candidate.result)
    throw new Error(`run ${candidate.run} is ${run.conclusion} at GitHub, the broker has ${candidate.result}`);
  return run;
}

async function until(limitMs, poll, what, probe) {
  const end = Date.now() + limitMs;
  for (;;) {
    const value = await probe();
    if (value !== undefined) return value;
    if (Date.now() >= end) throw new Error(`timeout: ${what}`);
    await sleep(poll);
  }
}
