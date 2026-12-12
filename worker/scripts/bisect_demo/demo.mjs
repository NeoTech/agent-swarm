// The demo of `coor queue merge bisect` (NeoTech/agent-swarm#367, docs/protocol.md section 20.2): a red post-merge run that covers several merged PRs of a throwaway repository, the real coor CLI, a local broker, git and the GitHub CLI. GitHub REST API docs (pulls, workflow runs, issue comments) and the GitHub Actions docs (skip instructions).

import { chmod, copyFile, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { home } from "../train_demo/demo.mjs";
import { coorAs, gitIn, must, sleep } from "../train_demo/tools.mjs";

const DEMO_DIR = fileURLToPath(new URL("../../../demo/red-main-bisect/", import.meta.url));
/** The name of a demo repository starts with this: the demo never pushes to a different repository. */
export const REPO_PREFIX = "coor-bisect-demo";
export const GATE = "coor-bisect-gate.yml";
export const POST_MERGE = "coor-bisect-post-merge.yml";
const BASE = "main";
const MERGER = "demo-merger";
const NAME = "coor bisect demo";
const EMAIL = "coor-bisect-demo@localhost";
/** The identity of each commit that the demo makes with git. GitHub makes the merge commits with the identity of the `gh` login (docs/red-main-bisect-demo.md). */
const AUTHOR = { GIT_AUTHOR_NAME: NAME, GIT_AUTHOR_EMAIL: EMAIL, GIT_COMMITTER_NAME: NAME, GIT_COMMITTER_EMAIL: EMAIL };

/** Refuse each repository that is not a throwaway demo repository: the demo pushes to its main. */
export function checkRepo(repo) {
  const match = /^([A-Za-z0-9-]+)\/([A-Za-z0-9._-]+)$/.exec(repo ?? "");
  if (match === null) throw new Error(`the demo repository must be <owner>/<name>, not "${repo}"`);
  if (!match[2].startsWith(REPO_PREFIX))
    throw new Error(`the demo repository name must start with "${REPO_PREFIX}" (a throwaway repository): ${repo}`);
  return repo;
}

/** A GitHub CLI that writes each call as one line in `log`, then runs `program`. Only the coor CLI uses it. */
async function recorder(dir, program) {
  const path = join(dir, "gh-recorder");
  const log = join(dir, "gh-calls.txt");
  await writeFile(log, "");
  const quoted = (text) => `'${text.replaceAll("'", "'\\''")}'`;
  await writeFile(
    path,
    `#!/bin/sh\n{ printf '%s' "$*" | tr '\\n' ' '; echo; } >> ${quoted(log)}\nexec ${quoted(program)} "$@"\n`,
  );
  await chmod(path, 0o755);
  const calls = async () => (await readFile(log, "utf8")).split("\n").filter(Boolean);
  return { path, calls };
}

/** The gate runs of a bisect answer, in test order: the lines `gate <sha>: <state> <url>`. */
export function gatesOf(output) {
  return [...output.matchAll(/^gate ([0-9a-f]{40}): (green|red) (\S+)$/gm)].map(([, sha, state, url]) => ({ sha, state, url }));
}

/**
 * Run the demo. `origin` is the git URL of `repo`, `bin` the coor binary, `brokerUrl` the local broker, `dir` an
 * empty work folder, `poll` the wait between two reads of the demo itself. Answers the report (docs/red-main-bisect-demo.md).
 */
export async function runDemo({ repo, origin, bin, brokerUrl, dir, gh: ghProgram, env = process.env, poll = 5_000, log = () => {} }) {
  checkRepo(repo);
  const program = ghProgram ?? (env.COOR_GH || "gh");
  const api = async (path, words = []) => JSON.parse(await must(program, ["api", ...words, `repos/${repo}/${path}`], { env, timeoutMs: 60_000 }));
  const tag = `demo-${Date.now().toString(36)}`;
  const clone = join(dir, "clone");
  const settings = join(dir, "settings");
  await mkdir(settings, { recursive: true });
  const gh = await recorder(dir, program);
  const as = async (agent, role) =>
    coorAs(bin, await home(settings, brokerUrl, repo, agent, role), { gh: gh.path, env, timeoutMs: 3_600_000 });
  const admin = await as("demo-admin", "admin");
  const ci = await as("demo-ci", "ci-reporter");
  const coor = await as(MERGER);
  await must("git", ["clone", "--quiet", origin, clone], { env });
  const git = gitIn(clone, env, AUTHOR);
  const head = async (ref) => (await git(["rev-parse", ref])).trim();

  /** Wait for the end of the post-merge push run of `sha`, then report it to the broker as a CI reporter does. */
  const postMerge = async (sha) => {
    for (let k = 0; k < 360; k += 1) {
      const { workflow_runs: runs } = await api(`actions/workflows/${POST_MERGE}/runs?head_sha=${sha}&event=push`).catch(
        (error) => {
          // GitHub does not know a workflow file that was pushed seconds ago, and a read can fail for a short time.
          if (k < 12 && /HTTP (404|5\d\d)/.test(error.message)) return { workflow_runs: [] };
          throw error;
        },
      );
      const run = runs[0];
      if (run?.status === "completed") {
        const result = run.conclusion === "success" ? "green" : "red";
        await ci(["queue", "merge", "main-result", "--base", BASE, "--head", sha, "--run", String(run.id), "--result", result]);
        return { id: run.id, url: run.html_url, result };
      }
      await sleep(poll);
    }
    throw new Error(`timeout: the post-merge run of ${sha} did not end`);
  };

  /** Put the template on the base branch with one new commit, and wait for its green post-merge run: the "last green". */
  const reset = async (why) => {
    await git(["fetch", "--quiet", "origin"]);
    await git(["checkout", "--quiet", "-B", BASE, `origin/${BASE}`]);
    for (const folder of ["src", "smoke"]) {
      await rm(join(clone, folder), { recursive: true, force: true });
      await mkdir(join(clone, folder), { recursive: true });
      await writeFile(join(clone, folder, "base.txt"), "base\n");
    }
    await mkdir(join(clone, ".github/workflows"), { recursive: true });
    await copyFile(join(DEMO_DIR, "gate.yml"), join(clone, ".github/workflows", GATE));
    await copyFile(join(DEMO_DIR, "post-merge.yml"), join(clone, ".github/workflows", POST_MERGE));
    for (const file of ["gate.sh", "post-merge.sh"]) await copyFile(join(DEMO_DIR, file), join(clone, file));
    await git(["add", "-A"]);
    await git(["commit", "--quiet", "--allow-empty", "-m", `demo ${tag}: ${why}`]);
    await git(["push", "--quiet", "origin", `HEAD:refs/heads/${BASE}`]);
    const sha = await head("HEAD");
    const run = await postMerge(sha);
    if (run.result !== "green") throw new Error(`the start commit ${sha} is not green: ${run.url}`);
    return sha;
  };

  /** Open one PR that adds one file. The `Agent:` line of the body names its author agent. */
  const openPr = async (start, name, n, [file, text]) => {
    const branch = `${tag}/${name}-${n}`;
    const agent = `demo-author-${name}-${n}`;
    await git(["checkout", "--quiet", "--detach", start]);
    await writeFile(join(clone, file), text);
    await git(["add", "-A"]);
    await git(["commit", "--quiet", "-m", `demo: add ${file}`]);
    const sha = await head("HEAD");
    await git(["push", "--quiet", "origin", `HEAD:refs/heads/${branch}`]);
    const body = `Red main bisect demo PR.\n\nAgent: ${agent} · demo`;
    const fields = [`title=demo ${tag}: ${name} ${n}`, `head=${branch}`, `base=${BASE}`, `body=${body}`];
    const pr = await api("pulls", ["-X", "POST", ...fields.flatMap((f) => ["-f", f])]);
    return { pr: pr.number, head: sha, agent, branch };
  };

  /** Merge one PR with a merge commit. `quiet` starts no post-merge run ([skip ci]): the next run covers this merge too. */
  const merge = async (p, quiet) => {
    const title = `Merge pull request #${p.pr}${quiet ? " [skip ci]" : ""}`;
    const words = ["-X", "PUT", "-f", "merge_method=merge", "-f", `sha=${p.head}`, "-f", `commit_title=${title}`];
    for (let attempt = 1; ; attempt += 1) {
      try {
        p.merge = (await api(`pulls/${p.pr}/merge`, words)).sha;
        return;
      } catch (error) {
        // GitHub refuses a merge while it computes the state of the PR (405, 409).
        if (attempt >= 10 || !/HTTP 40[59]/.test(error.message)) throw error;
        await sleep(poll);
      }
    }
  };

  const messages = async () => {
    const all = [];
    for (;;) {
      const after = all.at(-1)?.seq ?? 0;
      const res = await fetch(`${brokerUrl}/v1/channels/${repo}/messages?after=${after}&limit=500`, {
        headers: { Authorization: "Bearer dev:demo-admin:admin" },
      });
      if (!res.ok) throw new Error(`the broker refused the replay: HTTP ${res.status}`);
      const page = (await res.json()).messages;
      if (page.length === 0) break;
      all.push(...page);
    }
    return all.filter((m) => m.from === MERGER && String(m.body).startsWith("red main bisect"));
  };

  /** One bisect, with what it changed: its GitHub calls, the new gate runs and messages, and the comments of each PR. */
  const bisect = async (prs) => {
    const runs = async () => (await api(`actions/workflows/${GATE}/runs?event=workflow_dispatch&per_page=100`)).workflow_runs;
    const before = { calls: (await gh.calls()).length, runs: (await runs()).map((r) => r.id), messages: (await messages()).length };
    const words = ["--workflow", GATE, "--post-merge", POST_MERGE, "--poll-secs", "5", "--timeout-min", "15"];
    const out = await coor.try(["queue", "merge", "bisect", ...words]);
    if (out.code !== 0) throw new Error(`the bisect failed (exit ${out.code}): ${out.stderr.trim()}`);
    log(out.stdout.trim());
    const comments = {};
    for (const p of prs) comments[p.pr] = (await api(`issues/${p.pr}/comments`)).map((c) => ({ url: c.html_url, body: c.body }));
    return {
      output: out.stdout,
      gates: gatesOf(out.stdout),
      calls: (await gh.calls()).slice(before.calls),
      new_gate_runs: (await runs()).filter((r) => !before.runs.includes(r.id)).length,
      new_messages: (await messages()).slice(before.messages).map(({ to, body }) => ({ to, body })),
      comments,
    };
  };
  const rule = (value) =>
    admin(["queue", "merge", "rules", "--bisect-red-main", value, "--reason", "red main bisect demo (#367)"]);

  /** Merge one PR for each file, so that one red post-merge run covers all of them. Then bisect: rule off, on, on again. */
  const phase = async (name, files) => {
    const good = await reset(`the start of phase ${name}`);
    const prs = [];
    for (const [k, file] of files.entries()) prs.push(await openPr(good, name, k + 1, file));
    for (const p of prs) await merge(p, p !== prs.at(-1));
    log(`${name}: merged ${prs.map((p) => `#${p.pr}`).join(" ")}`);
    const run = await postMerge(prs.at(-1).merge);
    log(`${name}: post-merge run ${run.id} is ${run.result}`);
    await rule("false");
    const off = await bisect(prs);
    await rule("true");
    const first = await bisect(prs);
    const second = await bisect(prs);
    await git(["push", "--quiet", "origin", "--delete", ...prs.map((p) => p.branch)]);
    return { name, good, prs, post_merge: run, off, first, second };
  };

  const file = (folder, n, text = `${n}\n`) => [`${folder}/${tag}-${n}.txt`, text];
  const culprit = await phase("culprit", [1, 2, 3, 4, 5, 6, 7].map((n) => file("src", n, n === 3 ? "RED\n" : undefined)));
  const smoke = await phase("smoke", [1, 2].map((n) => file("smoke", n, n === 1 ? "RED\n" : undefined)));
  // The base stays green and clean after the demo.
  const end = await reset("the end");
  return { repo, tag, end, phases: [culprit, smoke] };
}
