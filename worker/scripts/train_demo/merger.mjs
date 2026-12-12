// The merger agent of a merge train (NeoTech/agent-swarm#349, docs/decisions/349-merge-train.md sections 7 and 8): it reads the train from the broker, checks each member at GitHub, builds each candidate with git, starts the gate, confirms results at GitHub, lands the members with gh pr merge and coor queue merge train land, and checks the tree. Git and GitHub CLI manuals.

import { checkRun, runGate } from "./gate.mjs";
import { sleep } from "./tools.mjs";

/** A live train state the merger acts in; each other state ends the train (section 6.1). */
const LIVE = new Set(["building", "split", "red", "green", "landing", "testing"]);

/** The candidates of the train base that have a result. */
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

/**
 * The tested candidate of the landing set: the newest green candidate whose PRs are the PRs of this set that
 * landed already (the last ones of `landed`) and then the members still to land. Before the first land it is a
 * candidate of the train base; after a land (also for a new holder, section 9, case 9) the base moved with it.
 */
export function testedCandidate(t) {
  const want = t.members.slice(0, t.landing).map((m) => m.pr);
  const fits = (c) => {
    const k = c.prs.length - want.length;
    if (c.result !== "green" || k < 0 || c.prs.slice(k).join() !== want.join()) return false;
    return k === 0 ? c.base_head === t.base_head : c.prs.slice(0, k).join() === t.landed.slice(-k).join();
  };
  return t.candidates.filter(fits).sort((a, b) => b.n - a.n)[0];
}

/**
 * Section 8, step 1 for one member read at GitHub (`gh pr view --json state,headRefOid,isDraft,mergeable,files`):
 * the reason of the `train_stop` that the member needs, or undefined. A member that is not alone in its train and
 * changes a path under a `train_solo_paths` prefix goes alone (section 10, rule 2). The repository's own merge
 * conditions (labels, hold lines) are not part of the demo.
 */
export function memberProblem(m, view, alone, soloPaths) {
  if (view.state !== "OPEN" || view.headRefOid !== m.head) return `head moved: #${m.pr}`;
  if (view.isDraft === true) return `not mergeable: #${m.pr}`;
  if (view.mergeable === "CONFLICTING") return `conflicts in candidate: #${m.pr}`;
  const files = (view.files ?? []).map((f) => f.path);
  if (!alone && files.some((path) => soloPaths.some((prefix) => path.startsWith(prefix)))) return `solo path: #${m.pr}`;
  return undefined;
}

/**
 * True when a GitHub CLI error is a rate limit of the account (GitHub REST and GraphQL docs, "Rate limits"): it is
 * not a fault of a PR. A 429 and "submitted too quickly" are the secondary limits.
 */
export const rateLimited = (text) => /rate limit|HTTP 429|submitted too quickly/i.test(text);

/** The merge entries of `base` in a `queue merge list` answer (`entries`; `main` is the post-merge results). */
export const queued = (list, base) => (list.entries ?? []).filter((e) => e.kind === "merge" && e.base === base);

/**
 * Report a gate step with the ci-reporter identity. When the gate workflow reported the same run already (it can
 * reach the broker), the broker answers 409 `stale_result` or `train_state`: that is not an error, and the answer
 * is undefined (read the train again).
 */
export async function relay(ci, args) {
  const out = await ci.try(args);
  if (out.code === 0) return JSON.parse(out.stdout).train;
  if (/stale_result|train_state/.test(out.stderr)) return undefined;
  throw new Error(`coor ${args.join(" ")} failed (exit ${out.code}): ${out.stderr.trim()}`);
}

/**
 * One merger. `coor` is the merger's CLI (in the clone, so `land` and `done` see its git), `ci` the ci-reporter CLI
 * that relays the gate result when the gate workflow cannot reach the broker, `git` the clone, `gh` the repository.
 */
export function merger({ coor, ci, git, gh, base = "main", gate = {}, soloPaths = [".github/"], log = () => {} }) {
  const report = { trains: [] };
  const poll = gate.poll ?? 5_000;
  const lease = (t) => ["--base", base, "--train", String(t.id), "--lease-id", t.lease_id];
  const stop = async (t, reason) => {
    log(`train ${t.id}: stop (${reason})`);
    return (await coor(["queue", "merge", "train", "stop", ...lease(t), "--reason", reason])).train;
  };
  /** The live train `t` from the broker; a train that is not live any more has ended. */
  const reread = async (t) => {
    const live = await coor(["queue", "merge", "train", "show", "--base", base]);
    return live.find((x) => x.id === t.id) ?? { ...t, state: "void", reason: "the train is not live" };
  };
  const view = (pr) => gh.json(["pr", "view", String(pr), "--json", "state,headRefOid,isDraft,mergeable,files"]);

  /** Section 8, steps 1 and 2: check each member, merge each head on the train base, push, send train_built. */
  async function build(t, row) {
    const size = nextSize(t);
    for (const m of t.members.slice(0, size)) {
      const problem = memberProblem(m, await view(m.pr), t.members.length === 1, soloPaths);
      if (problem !== undefined) return stop(t, problem);
    }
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
    const built = ["--base-head", start, "--candidate", candidate, "--prs", prs.join(",")];
    await coor(["queue", "merge", "train", "built", ...lease(t), ...built]);
    // Section 8, step 3: one gate run. The relay reports what the run shows at GitHub.
    const run = await runGate(gh, { base, train: t.id, candidate, ...gate });
    row.gate_runs.push({ candidate, prs, run: run.run, url: run.url, result: run.result });
    log(`train ${t.id}: gate run ${run.run} is ${run.result}`);
    const cand = ["--base", base, "--train", String(t.id), "--candidate", candidate, "--run", String(run.run)];
    await relay(ci, ["queue", "merge", "train", "started", ...cand]);
    return (await relay(ci, ["queue", "merge", "train", "result", ...cand, "--result", run.result])) ?? reread(t);
  }

  /** Section 8, step 4: read each result of the train base at GitHub, then confirm it. */
  async function confirm(t) {
    let train = t;
    for (const c of onBase(t).filter((x) => x.confirmed !== true).sort((a, b) => a.n - b.n)) {
      await checkRun(gh, t.id, c, base);
      const args = [...lease(train), "--candidate", c.commit, "--run", String(c.run)];
      train = (await coor(["queue", "merge", "train", "confirm", ...args])).train;
      if (train.state !== "red") break;
    }
    return train;
  }

  /**
   * `gh pr merge` with a short retry (GitHub can refuse a merge right after the one before). True when merged, false
   * when the PR cannot merge. `gh pr merge` uses the GraphQL API; when GitHub refuses it with a rate limit, the REST
   * API (a limit of its own) does the same merge. A limit of both is not a fault of the PR: it throws, and `drive`
   * stops the train. `row.merging` is set while the PR can be on the base without the knowledge of the broker.
   */
  async function merge(m, row) {
    for (let attempt = 1; attempt <= 3; attempt += 1) {
      row.merging = m.pr;
      const out = await gh.try(["pr", "merge", String(m.pr), "--merge", "--match-head-commit", m.head, "--delete-branch"]);
      if (out.code === 0) return true;
      log(`#${m.pr}: gh pr merge failed (try ${attempt}): ${out.stderr.trim()}`);
      // A failed call can have merged the PR (for example, only the delete of the branch failed): read it.
      let now = await restRead(m, row);
      if (now.merged === true) return true;
      if (now.state !== "open" || now.head.sha !== m.head) return false;
      if (rateLimited(out.stderr)) {
        row.merging = m.pr;
        const rest = await restMerge(m, now.head.ref);
        if (rest.code !== 0) {
          log(`#${m.pr}: the REST merge failed (try ${attempt}): ${rest.stderr.trim()}`);
          if (rateLimited(rest.stderr)) {
            delete row.merging; // GitHub refused the call before it did the merge.
            throw new Error(`the merge of #${m.pr} failed: ${rest.stderr.trim()}`);
          }
          now = await restRead(m, row);
        }
        if (rest.code === 0 || now.merged === true) {
          row.rest_merges.push(m.pr);
          return true;
        }
      }
      await sleep(poll * 2);
    }
    // GitHub can end the merge of the last try after its read: read once more before the PR gets the blame.
    return (await restRead(m, row)).merged === true;
  }

  /** Read a PR with the REST API ("Get a pull request"). A PR that is not merged clears `row.merging`. */
  async function restRead(m, row) {
    const out = await gh.api([`repos/${gh.repo}/pulls/${m.pr}`]);
    if (out.code !== 0) throw new Error(`the read of #${m.pr} failed, it can be merged: ${out.stderr.trim()}`);
    const pr = JSON.parse(out.stdout);
    if (pr.merged === false) delete row.merging;
    return pr;
  }

  /**
   * The merge of `gh pr merge --merge --match-head-commit` through the REST API ("Merge a pull request"): a merge
   * commit, refused with 409 when the PR head is not `sha`. Then delete the head branch, as `--delete-branch` does.
   */
  async function restMerge(m, branch) {
    const fields = ["-f", "merge_method=merge", "-f", `sha=${m.head}`];
    const out = await gh.api(["--method", "PUT", `repos/${gh.repo}/pulls/${m.pr}/merge`, ...fields]);
    if (out.code === 0) await git.try(["push", "--quiet", "origin", "--delete", branch]);
    return out;
  }

  /** Section 8, steps 4 to 6: land each member of the landing set in order, then the tree check. */
  async function land(t, row) {
    const tested = testedCandidate(t);
    if (tested === undefined) return stop(t, "no tested candidate of the landing set");
    await checkRun(gh, t.id, tested, base);
    let train = t;
    for (const m of t.members.slice(0, t.landing)) {
      await git(["fetch", "--quiet", "origin"]);
      if ((await git(["rev-parse", `origin/${base}`])).trim() !== train.base_head) return stop(train, "base moved");
      const problem = memberProblem(m, await view(m.pr), true, soloPaths);
      if (problem !== undefined) return stop(train, problem);
      const member = ["--pr", String(m.pr), "--head", m.head];
      await coor(["queue", "merge", "check", ...member, ...lease(train)]);
      // A failure before the merge stops the landing (section 8, step 5): the train does not wait for its lease.
      if (!(await merge(m, row))) return stop(train, `not mergeable: #${m.pr}`);
      train = (await coor(["queue", "merge", "train", "land", ...lease(train), ...member, "--repo", gh.repo])).train;
      delete row.merging;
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
    const members = first.members.map((m) => m.pr);
    const row = { id: first.id, members, gate_runs: [], landed: [], rest_merges: [], tree_match: [], branches: [] };
    report.trains.push(row);
    let t = first;
    try {
      for (let step = 0; LIVE.has(t.state); step += 1) {
        if (step > 40) throw new Error(`train ${t.id}: no end after 40 steps (state ${t.state})`);
        if (t.state === "building" || t.state === "split") t = await build(t, row);
        else if (t.state === "red") t = await confirm(t);
        else if (t.state === "green" || t.state === "landing") t = await land(t, row);
        else throw new Error(`train ${t.id}: the result of a candidate is missing (state testing)`);
      }
    } catch (error) {
      if (!rateLimited(error.message)) throw error;
      // A reason that names no member: each member goes back to the queue. A new train would meet the same limit, so
      // the run ends. No stop after a merge that the broker does not know yet (`merging`): the PR is on the base.
      if (row.merging !== undefined) log(`train ${t.id}: no stop, #${row.merging} can be merged already`);
      else await stop(t, "GitHub rate limit").catch((e) => log(`train ${t.id}: the stop failed: ${e.message}`));
      throw new Error(`train ${t.id}: the GitHub rate limit stopped the run; run again after the reset: ${error.message}`);
    } finally {
      // Section 8, step 7: delete the candidate branches of the train, also after an error.
      for (const b of row.branches) await git.try(["push", "--quiet", "origin", "--delete", b]);
    }
    row.end = t.state;
    row.reason = t.reason;
    log(`train ${t.id}: ${t.state} (${t.reason ?? ""})`);
    return row;
  }

  /** Serve the merge queue in train mode until no entry waits. */
  async function serve() {
    for (let n = 0; n < 20; n += 1) {
      const next = await coor.try(["queue", "merge", "next", "--base", base]);
      if (next.code === 0) {
        await drive(JSON.parse(next.stdout).train);
        continue;
      }
      if (!/queue_wait/.test(next.stderr))
        throw new Error(`coor queue merge next failed (exit ${next.code}): ${next.stderr.trim()}`);
      // queue_wait also means "each ready entry waits" (for example for its refresh): only an empty queue is done.
      const left = queued(await coor(["queue", "merge", "list"]), base);
      if (left.length === 0) return report;
      throw new Error(`the merge queue waits with ${left.length} entries: ${next.stderr.trim()}`);
    }
    throw new Error("the queue did not empty after 20 trains");
  }

  return { serve, drive, report };
}
