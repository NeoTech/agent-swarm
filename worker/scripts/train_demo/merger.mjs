// The merger agent of a merge train (NeoTech/agent-swarm#349, docs/decisions/349-merge-train.md sections 7 and 8): it reads the train from the broker, builds each candidate with git, starts the gate, confirms results at GitHub, lands the members with gh pr merge and coor queue merge train land, and checks the tree. Git and GitHub CLI manuals.

import { checkRun, runGate } from "./gate.mjs";

/** A live train state the merger acts in; each other state ends the train (section 6.1). */
const LIVE = new Set(["building", "split", "red", "green", "landing", "testing"]);

/** The candidates of the train base that have a result, as `{ size, c }`. */
function onBase(t) {
  return t.candidates.filter((c) => c.base_head === t.base_head && c.result !== undefined);
}

/**
 * The size of the next candidate (section 7). `building`: all members. `split` with `bisect`: the middle between
 * the longest green prefix and the shortest red prefix of the train base, so each run halves the open range.
 */
export function nextSize(t) {
  if (t.state === "building") return t.members.length;
  const done = onBase(t);
  const green = Math.max(0, ...done.filter((c) => c.result === "green").map((c) => c.prs.length));
  const red = Math.min(t.members.length, ...done.filter((c) => c.result === "red").map((c) => c.prs.length));
  if (red - green < 2) throw new Error(`train ${t.id}: no candidate to build between ${green} and ${red}`);
  return green + Math.ceil((red - green) / 2);
}

/** The tested candidate of the landing set: the green candidate of the train base with exactly those PRs. */
export function testedCandidate(t) {
  const prs = t.members.slice(0, t.landing).map((m) => m.pr);
  return onBase(t).find((c) => c.result === "green" && c.prs.join() === prs.join());
}

/**
 * One merger. `coor` is the merger's CLI (in the clone, so `land` and `done` see its git), `ci` the ci-reporter CLI
 * that relays the gate result when the gate workflow cannot reach the broker, `git` the clone, `gh` the repository.
 */
export function merger({ coor, ci, git, gh, base = "main", gate = {}, log = () => {} }) {
  const report = { trains: [] };
  const id = (t) => ["--base", base, "--train", String(t.id)];
  const lease = (t) => [...id(t), "--lease-id", t.lease_id];
  const stop = async (t, reason) => (await coor(["queue", "merge", "train", "stop", ...lease(t), "--reason", reason])).train;

  /** Section 8, step 2: merge each member head on the train base, push the candidate branch, send train_built. */
  async function build(t, row) {
    const size = nextSize(t);
    await git(["fetch", "--quiet", "origin"]);
    const origin = (await git(["rev-parse", `origin/${base}`])).trim();
    const start = t.base_head ?? origin;
    if (origin !== start) return stop(t, "base moved");
    await git(["checkout", "--quiet", "--detach", start]);
    for (const m of t.members.slice(0, size)) {
      await git(["fetch", "--quiet", "origin", `pull/${m.pr}/head`]);
      if ((await git(["rev-parse", "FETCH_HEAD"])).trim() !== m.head) return stop(t, `head moved: #${m.pr}`);
      const merged = await git.try(["merge", "--no-ff", "--no-edit", "-m", `train ${t.id}: merge #${m.pr}`, m.head]);
      if (merged.code !== 0) {
        await git.try(["merge", "--abort"]);
        return stop(t, `conflicts in candidate: #${m.pr}`);
      }
    }
    const candidate = (await git(["rev-parse", "HEAD"])).trim();
    const branch = `coor-train/${base}/${t.id}/${t.serial + 1}`;
    await git(["push", "--quiet", "origin", `${candidate}:refs/heads/${branch}`]);
    row.branches.push(branch);
    const prs = t.members.slice(0, size).map((m) => m.pr);
    log(`train ${t.id}: candidate ${candidate} = ${base} + #${prs.join(" + #")}`);
    const built = (
      await coor([
        "queue", "merge", "train", "built", ...lease(t),
        "--base-head", start, "--candidate", candidate, "--prs", prs.join(","),
      ])
    ).train;
    // Section 8, step 3: one gate run. The relay reports what the run shows at GitHub.
    const run = await runGate(gh, { base, train: t.id, candidate, ...gate });
    row.gate_runs.push({ candidate, prs, run: run.run, url: run.url, result: run.result });
    log(`train ${t.id}: gate run ${run.run} is ${run.result}`);
    const cand = ["--base", base, "--train", String(built.id), "--candidate", candidate, "--run", String(run.run)];
    await ci(["queue", "merge", "train", "started", ...cand]);
    return (await ci(["queue", "merge", "train", "result", ...cand, "--result", run.result])).train;
  }

  /** Section 8, step 4: read each result of the train base at GitHub, then confirm it. */
  async function confirm(t) {
    let train = t;
    for (const c of onBase(t).filter((x) => x.confirmed !== true).sort((a, b) => a.n - b.n)) {
      await checkRun(gh, t.id, c);
      const args = [...lease(train), "--candidate", c.commit, "--run", String(c.run)];
      train = (await coor(["queue", "merge", "train", "confirm", ...args])).train;
      if (train.state !== "red") break;
    }
    return train;
  }

  /** Section 8, steps 4 to 6: land each member of the landing set in order, then the tree check. */
  async function land(t, row) {
    const tested = testedCandidate(t);
    if (tested === undefined) return stop(t, "no tested candidate of the landing set");
    await checkRun(gh, t.id, tested);
    let train = t;
    for (const m of t.members.slice(0, t.landing)) {
      await git(["fetch", "--quiet", "origin"]);
      if ((await git(["rev-parse", `origin/${base}`])).trim() !== train.base_head) return stop(train, "base moved");
      const pr = await gh.json(["pr", "view", String(m.pr), "--json", "state,headRefOid,mergeable"]);
      if (pr.state !== "OPEN" || pr.headRefOid !== m.head) return stop(train, `head moved: #${m.pr}`);
      if (pr.mergeable === "CONFLICTING") return stop(train, `conflicts in candidate: #${m.pr}`);
      const member = ["--pr", String(m.pr), "--head", m.head];
      await coor(["queue", "merge", "check", ...member, ...lease(train)]);
      await gh(["pr", "merge", String(m.pr), "--merge", "--match-head-commit", m.head, "--delete-branch"]);
      train = (await coor(["queue", "merge", "train", "land", ...lease(train), ...member, "--repo", gh.repo])).train;
      row.landed.push(m.pr);
      log(`train ${t.id}: #${m.pr} landed as ${train.base_head ?? "?"}`);
      if (!LIVE.has(train.state)) return train;
    }
    const args = [...lease(train), "--main-head", train.base_head, "--candidate", tested.commit];
    const done = (await coor(["queue", "merge", "train", "done", ...args])).train;
    row.tree_match.push(await treeMatch(train.base_head, tested.commit));
    return done;
  }

  const treeMatch = async (a, b) =>
    (await git(["rev-parse", `${a}^{tree}`])).trim() === (await git(["rev-parse", `${b}^{tree}`])).trim();

  /** Drive one train from `next` to its end; answers its report row. */
  async function drive(first) {
    const row = { id: first.id, members: first.members.map((m) => m.pr), gate_runs: [], landed: [], tree_match: [], branches: [] };
    report.trains.push(row);
    let t = first;
    for (let step = 0; LIVE.has(t.state); step += 1) {
      if (step > 40) throw new Error(`train ${t.id}: no end after 40 steps (state ${t.state})`);
      if (t.state === "building" || t.state === "split") t = await build(t, row);
      else if (t.state === "red") t = await confirm(t);
      else if (t.state === "green" || t.state === "landing") t = await land(t, row);
      else throw new Error(`train ${t.id}: the result of a candidate is missing (state testing)`);
    }
    row.end = t.state;
    row.reason = t.reason;
    // Section 8, step 7: delete the candidate branches of the train.
    for (const b of row.branches) await git.try(["push", "--quiet", "origin", "--delete", b]);
    log(`train ${t.id}: ${t.state} (${t.reason ?? ""})`);
    return row;
  }

  /** Serve the merge queue in train mode until it is empty. */
  async function serve() {
    for (let n = 0; n < 20; n += 1) {
      const next = await coor.try(["queue", "merge", "next", "--base", base]);
      if (next.code !== 0) {
        if (/queue_wait|no work|empty|nothing/i.test(next.stderr)) return report;
        throw new Error(`coor queue merge next failed (exit ${next.code}): ${next.stderr.trim()}`);
      }
      await drive(JSON.parse(next.stdout).train);
    }
    throw new Error("the queue did not empty after 20 trains");
  }

  return { serve, drive, report };
}
