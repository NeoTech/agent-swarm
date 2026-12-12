#!/usr/bin/env node
// Test support: a stand-in for the GitHub CLI of the merge train demo (NeoTech/agent-swarm#349): pr create/view/merge/close, workflow run, run list/view on a local bare git repository. It implements only what worker/scripts/train_demo and `coor queue merge train land` call; GitHub CLI manual. No network.
//
// FAKE_GH_ORIGIN: the bare repository. FAKE_GH_STATE: the JSON state file (PRs and runs).

import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const origin = process.env.FAKE_GH_ORIGIN;
const statePath = process.env.FAKE_GH_STATE;
const AUTHOR = { GIT_AUTHOR_NAME: "fake gh", GIT_AUTHOR_EMAIL: "fake-gh@localhost" };
const env = { ...process.env, ...AUTHOR, GIT_COMMITTER_NAME: "fake gh", GIT_COMMITTER_EMAIL: "fake-gh@localhost" };

function fail(text, code = 1) {
  process.stderr.write(`fake gh: ${text}\n`);
  process.exit(code);
}
if (!origin || !statePath) fail("FAKE_GH_ORIGIN and FAKE_GH_STATE must be set");

const git = (args, options = {}) =>
  execFileSync("git", ["--git-dir", origin, ...args], { env, encoding: "utf8", ...options }).trim();
const tryGit = (args) => spawnSync("git", ["--git-dir", origin, ...args], { env, encoding: "utf8" });
const load = () => {
  try {
    return JSON.parse(readFileSync(statePath, "utf8"));
  } catch {
    return { prs: [], runs: [] };
  }
};
const save = (s) => writeFileSync(statePath, JSON.stringify(s, null, 2));

/** `--name value` options and `-f key=value` fields; the rest are words. */
function parse(argv) {
  const words = [];
  const opts = {};
  const fields = {};
  for (let k = 0; k < argv.length; k += 1) {
    const a = argv[k];
    if (a === "-f") {
      const [key, ...rest] = argv[++k].split("=");
      fields[key] = rest.join("=");
    } else if (a === "--merge" || a === "--delete-branch") opts[a.slice(2)] = true;
    else if (a.startsWith("--")) opts[a.slice(2)] = argv[++k];
    else words.push(a);
  }
  return { words, opts, fields };
}

const pick = (object, json) => Object.fromEntries(json.split(",").map((k) => [k, object[k] ?? null]));
const mergeTree = (a, b) => tryGit(["merge-tree", "--write-tree", a, b]);
const main = () => git(["rev-parse", "refs/heads/main"]);

/**
 * FAKE_GH_RATE_LIMIT: the calls that meet the rate limit of the account. `merge`: each `gh pr merge` (seen on GitHub,
 * #349); `merge+rest`: the REST merge too; `merge+view`: each `gh pr view` after the first `gh pr merge` too; `view`:
 * each `gh pr view`; `after`: `gh pr merge` merges the PR and then fails; `after+read`: the same, and the REST read
 * fails; `land`: `gh pr merge` works, then each `gh pr view` fails; `second`: after the first merge each `gh pr view`
 * fails, but not the read of the merge commit (so the first member lands).
 */
const LIMIT = process.env.FAKE_GH_RATE_LIMIT;
const LIMITED = "GraphQL: API rate limit already exceeded for user ID 1.";

function prView(s, number, json) {
  const merged = s.prs.some((p) => p.state === "MERGED");
  if (LIMIT === "view" || (LIMIT === "merge+view" && s.limited) || (LIMIT === "land" && merged)) fail(LIMITED);
  if (LIMIT === "second" && merged && json !== "mergeCommit") fail(LIMITED);
  const pr = s.prs.find((p) => p.number === number);
  if (!pr) fail(`no PR #${number}`);
  const open = pr.state === "OPEN";
  const view = {
    number,
    state: pr.state,
    headRefOid: pr.head,
    isDraft: false,
    mergeable: open ? (mergeTree(main(), pr.head).status === 0 ? "MERGEABLE" : "CONFLICTING") : "UNKNOWN",
    mergeCommit: pr.mergeCommit ? { oid: pr.mergeCommit } : null,
    files: open
      ? git(["diff", "--name-only", `${main()}...${pr.head}`])
          .split("\n")
          .filter(Boolean)
          .map((path) => ({ path }))
      : [],
  };
  return pick(view, json);
}

function prMerge(s, number, opts, rest = false) {
  const pr = s.prs.find((p) => p.number === number);
  if (!pr || pr.state !== "OPEN") fail(`PR #${number} is not open`);
  if (LIMIT === "merge+rest" || (!rest && (LIMIT === "merge" || LIMIT === "merge+view"))) {
    s.limited = true;
    save(s);
    fail(LIMITED);
  }
  // FAKE_GH_REFUSE_FIRST_MERGE=1: the first merge of each PR fails, as GitHub's 405 "Base branch was modified".
  if (process.env.FAKE_GH_REFUSE_FIRST_MERGE === "1" && !pr.refused) {
    pr.refused = true;
    save(s);
    fail("GraphQL: Base branch was modified. Review and try the merge again. (mergePullRequest)");
  }
  if (opts["match-head-commit"] !== pr.head) fail(`head of #${number} is not ${opts["match-head-commit"]}`);
  const before = main();
  const tree = mergeTree(before, pr.head);
  if (tree.status !== 0) fail(`PR #${number} has conflicts`);
  const message = `Merge pull request #${number} from ${pr.branch}`;
  const commit = git(["commit-tree", tree.stdout.trim().split("\n")[0], "-p", before, "-p", pr.head, "-m", message]);
  git(["update-ref", "refs/heads/main", commit, before]);
  if (opts["delete-branch"]) tryGit(["update-ref", "-d", `refs/heads/${pr.branch}`]);
  pr.state = "MERGED";
  pr.mergeCommit = commit;
}

/** The gate of demo/merge-train/gate.yml: `sh gate.sh` in the tree of the input `ref`. */
function workflowRun(s, workflow, fields) {
  const dir = mkdtempSync(join(tmpdir(), "fake-gh-run-"));
  try {
    git(["archive", "--format=tar", "-o", join(dir, "tree.tar"), fields.ref]);
    execFileSync("tar", ["-xf", "tree.tar"], { cwd: dir });
    const gate = spawnSync("sh", ["gate.sh"], { cwd: dir, encoding: "utf8" });
    const id = 9_000_000_000 + s.runs.length + 1;
    // As on GitHub: the run is not in the list at the first look, and it is in progress at the first view.
    s.runs.unshift({
      databaseId: id,
      workflow,
      workflowName: "coor train gate",
      headBranch: "main",
      displayTitle: `train ${fields.train} candidate ${fields.ref}`,
      status: "queued",
      conclusion: "",
      outcome: gate.status === 0 ? "success" : "failure",
      url: `https://github.invalid/runs/${id}`,
      event: "workflow_dispatch",
      lists: 0,
      views: 0,
    });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

const { words, opts, fields } = parse(process.argv.slice(2));
const s = load();
const [group, verb, arg] = words;
const out = (value) => process.stdout.write(typeof value === "string" ? `${value}\n` : `${JSON.stringify(value)}\n`);

if (group === "pr" && verb === "create") {
  const head = git(["rev-parse", `refs/heads/${opts.head}`]);
  const number = s.prs.length + 1;
  git(["update-ref", `refs/pull/${number}/head`, head]);
  s.prs.push({ number, branch: opts.head, head, state: "OPEN", title: opts.title });
  save(s);
  out(`https://github.invalid/${opts.repo}/pull/${number}`);
} else if (group === "pr" && verb === "view") {
  out(prView(s, Number(arg), opts.json));
} else if (group === "pr" && verb === "merge") {
  prMerge(s, Number(arg), opts);
  save(s);
  if (LIMIT === "after" || LIMIT === "after+read") fail(LIMITED);
} else if (group === "api" && opts.method === undefined && /^repos\/[^/]+\/[^/]+\/pulls\/[0-9]+$/.test(verb)) {
  // REST "Get a pull request".
  if (LIMIT === "after+read") fail("gh: API rate limit exceeded for user ID 1. (HTTP 403)");
  const pr = s.prs.find((p) => p.number === Number(verb.split("/")[4]));
  if (!pr) fail("HTTP 404");
  const head = { sha: pr.head, ref: pr.branch };
  out({ state: pr.state === "OPEN" ? "open" : "closed", merged: pr.state === "MERGED", head });
} else if (group === "api" && opts.method === "PUT" && /^repos\/[^/]+\/[^/]+\/pulls\/[0-9]+\/merge$/.test(verb)) {
  // REST "Merge a pull request": the head guard is `sha`; the head branch stays.
  if (fields.merge_method !== "merge") fail("the merge method is not merge");
  prMerge(s, Number(verb.split("/")[4]), { "match-head-commit": fields.sha }, true);
  save(s);
  out({ merged: true });
} else if (group === "pr" && verb === "close") {
  const pr = s.prs.find((p) => p.number === Number(arg));
  if (!pr) fail(`no PR #${arg}`);
  pr.state = "CLOSED";
  if (opts["delete-branch"]) tryGit(["update-ref", "-d", `refs/heads/${pr.branch}`]);
  save(s);
} else if (group === "workflow" && verb === "run") {
  if (opts.ref !== "main") fail("the gate runs with --ref main");
  workflowRun(s, arg, fields);
  save(s);
} else if (group === "run" && verb === "list") {
  const runs = s.runs.filter((r) => r.workflow === opts.workflow && (!opts.event || r.event === opts.event));
  for (const r of runs) r.lists += 1;
  save(s);
  const shown = runs.filter((r) => r.lists > 1);
  out(shown.slice(0, Number(opts.limit ?? 20)).map((r) => pick(r, opts.json)));
} else if (group === "run" && verb === "view") {
  const run = s.runs.find((r) => r.databaseId === Number(arg));
  if (!run) fail(`no run ${arg}`);
  run.views += 1;
  if (run.views === 1) run.status = "in_progress";
  else {
    run.status = "completed";
    run.conclusion = run.outcome;
  }
  save(s);
  out(pick(run, opts.json));
} else {
  fail(`unknown command: ${words.join(" ")}`, 2);
}
