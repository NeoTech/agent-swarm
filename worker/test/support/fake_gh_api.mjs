#!/usr/bin/env node
// Test support: a stand-in for `gh api` of the red main bisect demo (NeoTech/agent-swarm#367) on a local bare git repository: pulls, merges, workflow runs, dispatches, compare, commit pulls and issue comments. It implements only what worker/scripts/bisect_demo and `coor queue merge bisect` call; GitHub REST API docs. No network.
//
// FAKE_GH_ORIGIN: the bare repository. FAKE_GH_STATE: the JSON state file (PRs, runs and comments).

import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const { FAKE_GH_ORIGIN: origin, FAKE_GH_STATE: statePath } = process.env;
const AUTHOR = { GIT_AUTHOR_NAME: "fake gh", GIT_AUTHOR_EMAIL: "fake-gh@localhost" };
const env = { ...process.env, ...AUTHOR, GIT_COMMITTER_NAME: "fake gh", GIT_COMMITTER_EMAIL: "fake-gh@localhost" };
const git = (...args) => execFileSync("git", ["--git-dir", origin, ...args], { env, encoding: "utf8" }).trim();

function fail(text) {
  process.stderr.write(`gh: ${text}\n`);
  process.exit(1);
}

const [command, ...argv] = process.argv.slice(2);
if (command !== "api") fail(`unknown command: ${command}`);
let method = "GET";
let jq;
let target;
const fields = {};
for (let k = 0; k < argv.length; k += 1) {
  if (argv[k] === "-X") method = argv[++k];
  else if (argv[k] === "--jq") jq = argv[++k];
  else if (argv[k] === "-f") {
    const [key, ...rest] = argv[++k].split("=");
    fields[key] = rest.join("=");
  } else if (argv[k] !== "--paginate") target = new URL(argv[k], "https://api.invalid/");
}

let s = { prs: [], runs: [], comments: [] };
try {
  s = JSON.parse(readFileSync(statePath, "utf8"));
} catch {
  // The first call: no state yet.
}
const main = () => git("rev-parse", "refs/heads/main");

/** Add one run: `script` in the tree of `tested`. `pending` is the number of list reads that show it in progress. */
function addRun(workflow, event, script, tested, title, pending) {
  const dir = mkdtempSync(join(tmpdir(), "fake-gh-api-"));
  try {
    git("archive", "--format=tar", "-o", join(dir, "tree.tar"), tested);
    execFileSync("tar", ["-xf", "tree.tar"], { cwd: dir });
    const outcome = spawnSync("sh", [script], { cwd: dir }).status === 0 ? "success" : "failure";
    const id = 9_000_000_001 + s.runs.length;
    // As on GitHub: the head of a dispatch run is the head of the branch, not the tested commit.
    const run = { id, workflow, event, head_sha: main(), head_branch: "main", display_title: title, outcome, pending };
    s.runs.unshift({ ...run, html_url: `https://github.invalid/runs/${id}` });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

/** The push run of the head of main, when its message has no skip instruction. A push of git has no hook here: each list read looks. */
function pushRun() {
  const head = main();
  if (s.runs.some((r) => r.event === "push" && r.head_sha === head)) return;
  const message = git("show", "-s", "--format=%B", head);
  if (message.includes("[skip ci]")) return;
  addRun("coor-bisect-post-merge.yml", "push", "post-merge.sh", head, message.split("\n")[0], 1);
}

function listRuns(workflow, query) {
  pushRun();
  const shown = s.runs
    .filter((r) => r.workflow === workflow)
    .map((r) => {
      const ended = r.pending === 0;
      if (!ended) r.pending -= 1;
      // As on GitHub: a queued dispatch run shows the workflow name until its run-name is known.
      const title = !ended && r.event === "workflow_dispatch" ? "coor bisect gate" : r.display_title;
      return { ...r, display_title: title, status: ended ? "completed" : "queued", conclusion: ended ? r.outcome : null };
    })
    .filter((r) => ["event", "head_sha"].every((key) => !query.has(key) || r[key] === query.get(key)))
    .filter((r) => !query.has("branch") || r.head_branch === query.get("branch"))
    .filter((r) => !query.has("status") || r.conclusion === query.get("status"));
  return { total_count: shown.length, workflow_runs: shown.slice(0, Number(query.get("per_page") ?? 30)) };
}

const prBody = (p) => ({ number: p.number, body: p.body, merge_commit_sha: p.merge });

function mergePr(p) {
  // As GitHub can: the first merge of the first PR is refused while the state of the PR is not known.
  if (p.number === 1 && !p.refused) {
    p.refused = true;
    writeFileSync(statePath, JSON.stringify(s));
    fail("Pull Request is not mergeable (HTTP 405)");
  }
  if (fields.sha !== p.head || fields.merge_method !== "merge") fail("Head branch was modified (HTTP 409)");
  const before = main();
  const tree = git("merge-tree", "--write-tree", before, p.head).split("\n")[0];
  p.merge = git("commit-tree", tree, "-p", before, "-p", p.head, "-m", fields.commit_title);
  git("update-ref", "refs/heads/main", p.merge, before);
  pushRun();
  return { sha: p.merge, merged: true };
}

function compare(good, bad) {
  const ahead = spawnSync("git", ["--git-dir", origin, "merge-base", "--is-ancestor", good, bad]).status === 0;
  const lines = git("rev-list", "--reverse", "--topo-order", "--parents", `${good}..${bad}`).split("\n").filter(Boolean);
  const commits = lines.map((line) => {
    const [sha, ...parents] = line.split(" ");
    return { sha, parents: parents.map((parent) => ({ sha: parent })) };
  });
  return { status: ahead ? "ahead" : "diverged", total_commits: commits.length, commits };
}

function answer() {
  const path = target.pathname.split("/").slice(4).join("/");
  const is = (verb, pattern) => (method === verb ? pattern.exec(path) : null);
  let m;
  if (is("POST", /^pulls$/)) {
    const pr = { number: s.prs.length + 1, body: fields.body, head: git("rev-parse", `refs/heads/${fields.head}`), merge: null };
    s.prs.push(pr);
    return prBody(pr);
  }
  if ((m = is("PUT", /^pulls\/(\d+)\/merge$/))) return mergePr(s.prs[Number(m[1]) - 1]);
  if ((m = is("GET", /^actions\/workflows\/([^/]+)\/runs$/))) return listRuns(m[1], target.searchParams);
  if (is("POST", /^actions\/workflows\/coor-bisect-gate\.yml\/dispatches$/)) {
    const commit = fields["inputs[ref]"];
    if (fields.ref !== "main" || !commit) fail("Unexpected inputs provided (HTTP 422)");
    // The first gate run shows "in progress" at one list read, so the wait of the bisect runs.
    const first = s.runs.every((r) => r.event !== "workflow_dispatch");
    addRun("coor-bisect-gate.yml", "workflow_dispatch", "gate.sh", commit, `gate ${commit}`, first ? 1 : 0);
    return undefined;
  }
  if ((m = is("GET", /^compare\/([0-9a-f]{40})\.\.\.([0-9a-f]{40})$/))) return compare(m[1], m[2]);
  if ((m = is("GET", /^commits\/([0-9a-f]{40})\/pulls$/))) return s.prs.filter((p) => p.merge === m[1]).map(prBody);
  if ((m = is("GET", /^issues\/(\d+)\/comments$/))) return s.comments.filter((c) => c.issue === Number(m[1]));
  if ((m = is("POST", /^issues\/(\d+)\/comments$/))) {
    const html_url = `https://github.invalid/comments/${s.comments.length + 1}`;
    s.comments.push({ issue: Number(m[1]), author_association: "OWNER", user: { type: "User" }, body: fields.body, html_url });
    return s.comments.at(-1);
  }
  return fail(`Not Found: ${method} ${path} (HTTP 404)`);
}

let value = answer();
writeFileSync(statePath, JSON.stringify(s));
if (jq !== undefined) {
  if (jq !== ".[] | {association: .author_association, type: .user.type, body}") fail(`unknown --jq: ${jq}`);
  value = value.map((c) => JSON.stringify({ association: c.author_association, body: c.body, type: c.user.type }));
  process.stdout.write(value.map((line) => `${line}\n`).join(""));
} else if (value !== undefined) process.stdout.write(JSON.stringify(value));
