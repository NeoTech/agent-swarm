// The child processes of the merge train demo (NeoTech/agent-swarm#349, docs/decisions/349-merge-train.md section 8): git, the GitHub CLI and the coor CLI, each with a timeout. Node child_process docs.

import { spawn } from "node:child_process";

/** Run one program. Answers `{ code, stdout, stderr }`; never rejects for a non-zero exit. */
export function runProgram(program, args, { cwd, env, timeoutMs = 120_000 } = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(program, args, { cwd, env: env ?? process.env, stdio: ["ignore", "pipe", "pipe"] });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (chunk) => (stdout += chunk));
    child.stderr.on("data", (chunk) => (stderr += chunk));
    const timer = setTimeout(() => child.kill(), timeoutMs);
    child.on("error", (error) => {
      clearTimeout(timer);
      reject(new Error(`${program}: ${error.message}`));
    });
    child.on("close", (code) => {
      clearTimeout(timer);
      resolve({ code, stdout, stderr });
    });
  });
}

/** Run one program and fail with its output when the exit is not 0. Answers stdout. */
export async function must(program, args, options = {}) {
  const out = await runProgram(program, args, options);
  if (out.code !== 0) {
    const shown = args.join(" ");
    throw new Error(`${program} ${shown} failed (exit ${out.code}): ${out.stderr.trim() || out.stdout.trim()}`);
  }
  return out.stdout;
}

/** The identity of each commit that the demo makes: a generic name, no personal data (AGENTS.md, Privacy). */
export const DEMO_AUTHOR = {
  GIT_AUTHOR_NAME: "coor train demo",
  GIT_AUTHOR_EMAIL: "coor-train-demo@localhost",
  GIT_COMMITTER_NAME: "coor train demo",
  GIT_COMMITTER_EMAIL: "coor-train-demo@localhost",
};

/** git in the folder `dir`. `author` is the generic identity of its commits. */
export function gitIn(dir, env = process.env, author = DEMO_AUTHOR) {
  const git = (args, options = {}) => must("git", args, { cwd: dir, env: { ...env, ...author }, ...options });
  git.try = (args) => runProgram("git", args, { cwd: dir, env: { ...env, ...author } });
  return git;
}

/** The GitHub CLI (`gh`, or COOR_GH) for the repository `repo`. `json` parses the answer. */
export function ghFor(repo, program = process.env.COOR_GH || "gh", env = process.env) {
  const gh = (args, options = {}) => must(program, [...args, "--repo", repo], { env, timeoutMs: 60_000, ...options });
  gh.json = async (args) => JSON.parse(await gh(args));
  gh.try = (args) => runProgram(program, [...args, "--repo", repo], { env, timeoutMs: 60_000 });
  // `gh api` takes the repository in the path, not with --repo.
  gh.api = (args) => runProgram(program, ["api", ...args], { env, timeoutMs: 60_000 });
  gh.program = program;
  gh.repo = repo;
  return gh;
}

/**
 * The coor CLI with one settings folder (`home`): one agent, one role. A refusal (exit not 0) throws, with the
 * broker error in the message; `coor.try` answers the raw output instead.
 */
export function coorAs(bin, home, { cwd, gh, env = process.env, timeoutMs = 180_000 } = {}) {
  const childEnv = { ...env, COOR_HOME: home, ...(gh ? { COOR_GH: gh } : {}) };
  // The settings folder decides the broker, the channel and the agent: no outside value may change them.
  for (const key of ["COOR_WORKER_URL", "COOR_CHANNEL", "COOR_AGENT_ID"]) delete childEnv[key];
  const options = { cwd, env: childEnv, timeoutMs };
  const coor = async (args) => {
    const out = await must(bin, args, options);
    return JSON.parse(out);
  };
  coor.try = (args) => runProgram(bin, args, options);
  return coor;
}

/** Wait `ms` milliseconds. */
export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
