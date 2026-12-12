// The demo of stage 3 of the merge train (NeoTech/agent-swarm#349, docs/decisions/349-merge-train.md section 13): three PRs land on one gate run, then a red PR leaves the queue through the split. A throwaway repository, a local broker, the coor CLI, git and the GitHub CLI.

import { chmod, copyFile, mkdir, mkdtemp, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { GATE_WORKFLOW } from "./gate.mjs";
import { merger } from "./merger.mjs";
import { coorAs, ghFor, gitIn } from "./tools.mjs";

const DEMO_DIR = fileURLToPath(new URL("../../../demo/merge-train/", import.meta.url));
/** The name of a demo repository starts with this: the demo never pushes to a different repository. */
export const REPO_PREFIX = "coor-train-demo";
/** The throwaway repository of the red main bisect demo (#367); the owner allowed the train run on it too (#349). */
export const SHARED_PREFIX = "coor-bisect-demo";

/** Refuse each repository that is not a throwaway demo repository (section 13: "not Camcraft"). */
export function checkRepo(repo) {
  const match = /^([A-Za-z0-9-]+)\/([A-Za-z0-9._-]+)$/.exec(repo ?? "");
  if (match === null) throw new Error(`the demo repository must be <owner>/<name>, not "${repo}"`);
  if (!match[2].startsWith(REPO_PREFIX) && !match[2].startsWith(SHARED_PREFIX))
    throw new Error(
      `the demo repository name must start with "${REPO_PREFIX}" or "${SHARED_PREFIX}" (a throwaway repository): ${repo}`,
    );
  return repo;
}

/** One settings folder of the local broker. The token `dev:<agent>[:<role>]` is the local test identity of worker/src/auth.ts; it is not a secret. */
export async function home(dir, url, channel, agent, role) {
  const folder = await mkdtemp(join(dir, `${agent}-`));
  await writeFile(join(folder, "config.toml"), `worker_url = "${url}"\nchannel = "${channel}"\nagent_id = "${agent}"\n`);
  await writeFile(join(folder, "credentials"), `token = "dev:${agent}${role ? `:${role}` : ""}"\n`);
  await chmod(join(folder, "credentials"), 0o600);
  return folder;
}

/** Put the gate on the base branch of an empty repository; a repository with a base must have the gate already. */
async function seed(git, base) {
  const heads = await git(["ls-remote", "--heads", "origin", base]);
  if (heads.trim() !== "") {
    await git(["fetch", "--quiet", "origin"]);
    const file = await git.try(["cat-file", "-e", `origin/${base}:.github/workflows/${GATE_WORKFLOW}`]);
    if (file.code !== 0) throw new Error(`origin/${base} has no .github/workflows/${GATE_WORKFLOW}: use an empty repository`);
    return;
  }
  const work = await git(["rev-parse", "--show-toplevel"]);
  const dir = work.trim();
  await mkdir(join(dir, ".github/workflows"), { recursive: true });
  await mkdir(join(dir, "src"), { recursive: true });
  await copyFile(join(DEMO_DIR, "gate.yml"), join(dir, ".github/workflows", GATE_WORKFLOW));
  await copyFile(join(DEMO_DIR, "gate.sh"), join(dir, "gate.sh"));
  await writeFile(join(dir, "src/base.txt"), "base\n");
  await writeFile(join(dir, "README.md"), "Throwaway repository of the coor merge train demo (NeoTech/agent-swarm#349).\n");
  await git(["checkout", "--quiet", "-B", base]);
  await git(["add", "-A"]);
  await git(["commit", "--quiet", "-m", "demo: the gate of the merge train"]);
  await git(["push", "--quiet", "origin", `HEAD:refs/heads/${base}`]);
  await git(["fetch", "--quiet", "origin"]);
}

/** Open one PR that adds `src/<tag>-<name>.txt` with `text` (a new file in each run). Answers `{ pr, head, name, file }`. */
async function openPr(git, gh, base, tag, name, text) {
  const branch = `${tag}/${name}`;
  const file = `src/${tag}-${name}.txt`;
  await git(["checkout", "--quiet", "--detach", `origin/${base}`]);
  const dir = (await git(["rev-parse", "--show-toplevel"])).trim();
  await writeFile(join(dir, file), text);
  await git(["add", "-A"]);
  await git(["commit", "--quiet", "-m", `demo: add ${file}`]);
  const head = (await git(["rev-parse", "HEAD"])).trim();
  await git(["push", "--quiet", "origin", `HEAD:refs/heads/${branch}`]);
  const title = `demo ${tag}: ${name}`;
  const url = await gh(["pr", "create", "--base", base, "--head", branch, "--title", title, "--body", "Merge train demo PR."]);
  const pr = Number(/\/pull\/([0-9]+)\s*$/.exec(url.trim())?.[1]);
  if (!Number.isSafeInteger(pr)) throw new Error(`gh pr create gave no PR URL: ${url.trim()}`);
  return { pr, head, name, file };
}

/**
 * Run the demo. `origin` is the git URL of `repo`, `bin` the coor binary, `brokerUrl` the local broker, `dir` an
 * empty work folder. Answers the report: for each phase the trains, their gate runs, landings and tree checks.
 */
export async function runDemo({ repo, origin, bin, brokerUrl, dir, gh: ghProgram, env = process.env, gate = {}, log = () => {} }) {
  checkRepo(repo);
  const base = "main";
  const tag = `demo-${Date.now().toString(36)}`;
  const clone = join(dir, "clone");
  await mkdir(clone, { recursive: true });
  const git = gitIn(clone, env);
  await git(["init", "--quiet"]);
  await git(["remote", "add", "origin", origin]);
  const gh = ghFor(repo, ghProgram ?? env.COOR_GH ?? "gh", env);
  await seed(git, base);
  const settings = join(dir, "settings");
  await mkdir(settings, { recursive: true });
  const as = async (agent, role, cwd) =>
    coorAs(bin, await home(settings, brokerUrl, repo, agent, role), { cwd, gh: gh.program, env });
  const admin = await as("demo-admin", "admin");
  const reviewer = await as("demo-reviewer");
  const ci = await as("demo-ci", "ci-reporter");
  const coor = await as("demo-merger", "", clone);
  const rules = ["--require-clean-review", "true", "--train", "true", "--train-max", "3", "--train-job-min", "10"];
  await admin(["queue", "merge", "rules", ...rules, "--train-timeout-min", "30", "--reason", "merge train demo (#349)"]);

  /** A clean review of each head, then each author enqueues its PR (section 10: train mode needs a clean review). */
  const enqueue = async (prs) => {
    for (const p of prs) {
      const id = ["--pr", String(p.pr), "--head", p.head, "--base", base];
      await reviewer(["queue", "review", "enqueue", ...id, "--host", "demo-host"]);
      const lease = await reviewer(["queue", "review", "next", ...id]);
      await reviewer(["queue", "review", "release", ...id, "--lease-id", lease.lease_id, "--verdict", "clean"]);
      const author = await as(`demo-author-${p.pr}`);
      await author(["queue", "merge", "enqueue", ...id]);
    }
  };
  const phase = async (name, specs) => {
    const prs = [];
    for (const [file, text] of specs) prs.push(await openPr(git, gh, base, `${tag}-${name}`, file, text));
    await enqueue(prs);
    log(`${name}: PRs ${prs.map((p) => `#${p.pr}`).join(" ")} are in the merge queue`);
    const run = await merger({ coor, ci, git, gh, base, gate, log }).serve();
    return { name, prs, trains: run.trains, queue: await coor(["queue", "merge", "list"]) };
  };

  const green = await phase("green", [["a", "a\n"], ["b", "b\n"], ["c", "c\n"]]);
  const red = await phase("red", [["d", "d\n"], ["red", "RED\n"], ["f", "f\n"]]);
  // The failing PR stays open on GitHub; the demo closes it, so the throwaway repository stays clean.
  const failing = red.prs.find((p) => p.name === "red");
  if (failing) await gh(["pr", "close", String(failing.pr), "--delete-branch"]);
  await git(["fetch", "--quiet", "origin"]);
  const mainHead = (await git(["rev-parse", `origin/${base}`])).trim();
  const files = (await git(["ls-tree", "--name-only", `origin/${base}`, "src/"])).trim().split("\n");
  return { repo, tag, main_head: mainHead, main_files: files, phases: [green, red] };
}
