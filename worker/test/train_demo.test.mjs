// End-to-end test of the merge train demo of NeoTech/agent-swarm#349 (docs/decisions/349-merge-train.md section 13, stage 3) without a network: the real coor CLI binary, the real Worker in workerd (Miniflare), a local bare git repository as origin and a GitHub CLI stand-in (test/support/fake_gh.mjs) that runs demo/merge-train/gate.sh. It is skipped, with a warning line, if the binary is not built. No Cloudflare account, no GitHub.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmod, mkdtemp, readdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { startBroker } from "./support/broker.mjs";
import { BIN, skip as noBinary } from "./support/cli_bin.mjs";
import { reportProblems } from "../scripts/train_demo/check.mjs";
import { checkRepo, runDemo } from "../scripts/train_demo/demo.mjs";
import { queued } from "../scripts/train_demo/merger.mjs";
import { coorAs } from "../scripts/train_demo/tools.mjs";

const FAKE_GH = fileURLToPath(new URL("./support/fake_gh.mjs", import.meta.url));
const REPO = "example/coor-train-demo-local";
// The gh stand-in is a shell script that starts node: not on Windows (the Worker tests run on Linux in CI).
const skip = noBinary || (process.platform === "win32" ? "the gh stand-in needs a POSIX shell" : false);

let mf;
let url;
let dir;
before(async () => {
  if (skip) return;
  mf = await startBroker({ listen: true });
  url = String(await mf.ready).replace(/\/$/, "");
  dir = await mkdtemp(join(tmpdir(), "coor-train-demo-"));
});
after(async () => {
  await mf?.dispose();
  if (dir) await rm(dir, { recursive: true, force: true });
});

const git = (args) => execFileSync("git", args, { encoding: "utf8" }).trim();

test("the demo refuses a repository that is not a throwaway demo repository", () => {
  assert.equal(checkRepo("someone/coor-train-demo"), "someone/coor-train-demo");
  assert.equal(checkRepo("someone/coor-train-demo-2"), "someone/coor-train-demo-2");
  assert.equal(checkRepo("someone/coor-bisect-demo"), "someone/coor-bisect-demo");
  for (const bad of ["NeoTech/Camcraft", "NeoTech/agent-swarm", "coor-train-demo", "a/b/coor-train-demo", "coor-bisect-demo", "", undefined])
    assert.throws(() => checkRepo(bad), /demo repository/);
});

test(
  "demo: three PRs land on one gate run with tree_match, then a red PR leaves the queue through the bisect split",
  { skip, timeout: 240_000 },
  async () => {
    const origin = join(dir, "origin.git");
    git(["init", "--quiet", "--bare", "--initial-branch", "main", origin]);
    const gh = join(dir, "gh");
    await writeFile(gh, `#!/bin/sh\nexec "${process.execPath}" "${FAKE_GH}" "$@"\n`);
    await chmod(gh, 0o755);
    // Each first `gh pr merge` fails as GitHub's 405 can: the merger tries again and the train still lands.
    const env = {
      ...process.env,
      FAKE_GH_ORIGIN: origin,
      FAKE_GH_STATE: join(dir, "gh-state.json"),
      FAKE_GH_REFUSE_FIRST_MERGE: "1",
    };
    const work = join(dir, "work");
    const report = await runDemo({ repo: REPO, origin, bin: BIN, brokerUrl: url, dir: work, gh, env, gate: { poll: 10 } });
    const [green, red] = report.phases;

    // Phase 1, the green path (section 13, stage 3): one train of three, one gate run, three landings in order.
    assert.equal(green.trains.length, 1, JSON.stringify(green.trains));
    const [t1] = green.trains;
    const prs1 = green.prs.map((p) => p.pr);
    assert.deepEqual(t1.members, prs1);
    assert.equal(t1.gate_runs.length, 1, "one gate run for the train of three");
    assert.deepEqual(t1.gate_runs[0].prs, prs1);
    assert.equal(t1.gate_runs[0].result, "green");
    assert.deepEqual(t1.landed, prs1);
    assert.deepEqual(t1.tree_match, [true], "the landed tree is the tested tree");
    assert.equal(t1.end, "landed");
    // Each landing is a merge commit on main: first parent the train base, second parent the PR head.
    const merges = git(["--git-dir", origin, "rev-list", "--merges", "--first-parent", "--reverse", "main"]).split("\n");
    const seconds = merges.map((m) => git(["--git-dir", origin, "rev-parse", `${m}^2`]));
    assert.deepEqual(seconds.slice(0, 3), green.prs.map((p) => p.head));
    assert.equal(
      git(["--git-dir", origin, "rev-parse", `${merges[2]}^{tree}`]),
      git(["--git-dir", origin, "rev-parse", `${t1.gate_runs[0].candidate}^{tree}`]),
    );

    // Phase 2, the split on red: the failing PR leaves the queue; the good PRs land; main never gets RED.
    const byName = Object.fromEntries(red.prs.map((p) => [p.name, p.pr]));
    const landed = red.trains.flatMap((t) => t.landed);
    assert.deepEqual(landed, [byName.d, byName.f]);
    assert.equal(landed.includes(byName.red), false);
    const runs = red.trains.flatMap((t) => t.gate_runs);
    assert.deepEqual(
      runs.map((r) => [r.prs, r.result]),
      [
        [[byName.d, byName.red, byName.f], "red"],
        [[byName.d, byName.red], "red"],
        [[byName.d], "green"],
        [[byName.f], "green"],
      ],
      "bisect: full red, half red, first green names the failing PR; the PR after it forms a new train",
    );
    assert.ok(red.trains.flatMap((t) => t.tree_match).every((m) => m === true));
    assert.deepEqual(red.trains.map((t) => t.end), ["landed", "landed"]);
    assert.ok(Array.isArray(red.queue.entries), JSON.stringify(red.queue));
    assert.deepEqual(queued(red.queue, "main"), [], "the merge queue is empty: the red PR left it");
    assert.deepEqual(queued(green.queue, "main"), []);
    const files = (names, phase) => phase.prs.filter((p) => names.includes(p.name)).map((p) => p.file);
    const expected = ["src/base.txt", ...files(["a", "b", "c"], green), ...files(["d", "f"], red)];
    assert.deepEqual(report.main_files.sort(), expected.sort());
    assert.equal(report.main_files.includes(files(["red"], red)[0]), false);

    // Section 8, step 7: no candidate branch is left on the origin.
    assert.equal(git(["--git-dir", origin, "for-each-ref", "refs/heads/coor-train/"]), "");

    // A second run on the same repository: the gate is on main already, and each run uses new files.
    const again = await runDemo({ repo: REPO, origin, bin: BIN, brokerUrl: url, dir: join(dir, "work2"), gh, env, gate: { poll: 10 } });
    assert.notEqual(again.tag, report.tag);
    assert.equal(again.phases[0].trains.length, 1);
    assert.equal(again.phases[0].trains[0].gate_runs.length, 1);
    assert.deepEqual(again.phases[0].trains[0].tree_match, [true]);
    assert.equal(again.main_files.length, report.main_files.length + 5);

    // The check of the command passes for both reports; train_demo_unit.test.mjs has the reports that fail.
    assert.deepEqual(reportProblems(report), []);
    assert.deepEqual(reportProblems(again), []);
  },
);

/** A demo run with the GitHub rate limit `limit`, in a channel of its own: the queues of the other tests stay empty. */
async function limitedRun(limit) {
  const name = `limited-${limit.replace("+", "-")}`;
  const origin = join(dir, `${name}.git`);
  git(["init", "--quiet", "--bare", "--initial-branch", "main", origin]);
  const gh = join(dir, `gh-${name}`);
  await writeFile(gh, `#!/bin/sh\nexec "${process.execPath}" "${FAKE_GH}" "$@"\n`);
  await chmod(gh, 0o755);
  const state = join(dir, `gh-${name}.json`);
  const env = { ...process.env, FAKE_GH_ORIGIN: origin, FAKE_GH_STATE: state, FAKE_GH_RATE_LIMIT: limit };
  const lines = [];
  const work = join(dir, name);
  const log = (line) => lines.push(line);
  const run = runDemo({ repo: `${REPO}-${name}`, origin, bin: BIN, brokerUrl: url, dir: work, gh, env, gate: { poll: 10 }, log });
  return { run, lines, work, origin, env };
}

/** The CLI of the demo merger, to read the broker after a run that failed. */
async function mergerOf(work, env) {
  const folder = (await readdir(join(work, "settings"))).find((name) => name.startsWith("demo-merger-"));
  return coorAs(BIN, join(work, "settings", folder), { env });
}

test("demo: when the rate limit refuses only gh pr merge, each member lands with the REST merge", { skip, timeout: 120_000 }, async () => {
  const { run, origin } = await limitedRun("merge");
  const report = await run;
  assert.deepEqual(reportProblems(report), []);
  const trains = report.phases.flatMap((p) => p.trains);
  assert.deepEqual(trains.map((t) => t.rest_merges), trains.map((t) => t.landed), "the report names each REST merge");
  // Each landing is a merge commit of the PR head, and the head branches are deleted.
  const merges = git(["--git-dir", origin, "rev-list", "--merges", "--first-parent", "--reverse", "main"]).split("\n");
  const heads = report.phases.flatMap((p) => p.prs).filter((p) => p.name !== "red").map((p) => p.head);
  assert.deepEqual(merges.map((m) => git(["--git-dir", origin, "rev-parse", `${m}^2`])), heads);
  assert.equal(git(["--git-dir", origin, "for-each-ref", "--format=%(refname)", "refs/heads/"]), "refs/heads/main");
});

test("demo: a gh pr merge that merged and then failed is a landing, with no second merge", { skip, timeout: 120_000 }, async () => {
  const report = await (await limitedRun("after")).run;
  assert.deepEqual(reportProblems(report), []);
  assert.deepEqual(report.phases.flatMap((p) => p.trains).flatMap((t) => t.rest_merges), []);
});

// A REST merge, a gh pr merge that failed after the merge, and a gh pr merge that worked: then the limit hides the merge.
for (const limit of ["merge+view", "after+read", "land"])
  test(`demo: no stop when the rate limit (${limit}) hides a merge from the broker`, { skip, timeout: 120_000 }, async () => {
    const { run, lines, work, origin, env } = await limitedRun(limit);
    await assert.rejects(run, /the GitHub rate limit stopped the run/);
    const text = lines.join("\n");
    assert.match(text, /no stop, #1 can be merged already/);
    assert.doesNotMatch(text, /: stop \(/);
    assert.equal(git(["--git-dir", origin, "rev-list", "--count", "--merges", "--first-parent", "main"]), "1");
    // The train stays live, so the broker does not give a merged PR back to the queue.
    const live = await (await mergerOf(work, env))(["queue", "merge", "train", "show", "--base", "main"]);
    assert.deepEqual(live.map((t) => t.members.map((m) => m.pr)), [[1, 2, 3]]);
  });

// The limit of both merge APIs, of the first read, and of the read of the second member after the first one landed.
for (const [limit, gateRuns, left] of [["merge+rest", 1, [1, 2, 3]], ["view", 0, [1, 2, 3]], ["second", 1, [2, 3]]])
  test(`demo: the GitHub rate limit (${limit}) stops the run and blames no PR`, { skip, timeout: 120_000 }, async () => {
    const { run, lines, work, origin, env } = await limitedRun(limit);
    await assert.rejects(run, /the GitHub rate limit stopped the run; run again after the reset/);
    const text = lines.join("\n");
    assert.match(text, /stop \(GitHub rate limit\)/);
    assert.doesNotMatch(text, /not mergeable/, "a rate limit is not a fault of the PR");
    assert.equal((text.match(/gate run [0-9]+ is/g) ?? []).length, gateRuns, "no new train, no second gate run");
    // The broker keeps each PR that did not land in the queue, no train is live, and no candidate branch is left.
    const coor = await mergerOf(work, env);
    assert.deepEqual(queued(await coor(["queue", "merge", "list"]), "main").map((e) => e.pr), left);
    assert.deepEqual(await coor(["queue", "merge", "train", "show", "--base", "main"]), []);
    assert.equal(git(["--git-dir", origin, "for-each-ref", "refs/heads/coor-train/"]), "");
  });
