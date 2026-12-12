// End-to-end test of the red main bisect demo of NeoTech/agent-swarm#367 (docs/protocol.md section 20.2) without a network: the real coor CLI binary, the real Worker in workerd (Miniflare), a local bare git repository as origin and a `gh api` stand-in (test/support/fake_gh_api.mjs) that runs the scripts of demo/red-main-bisect. It is skipped, with a warning line, if the binary is not built. No Cloudflare account, no GitHub.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmod, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { startBroker } from "./support/broker.mjs";
import { BIN, skip as noBinary } from "./support/cli_bin.mjs";
import { checkReport } from "../scripts/bisect_demo/check.mjs";
import { checkRepo, gatesOf, runDemo } from "../scripts/bisect_demo/demo.mjs";

const FAKE_GH = fileURLToPath(new URL("./support/fake_gh_api.mjs", import.meta.url));
const REPO = "example/coor-bisect-demo-local";
// The gh stand-in is a shell script that starts node: not on Windows (the Worker tests run on Linux in CI).
const skip = noBinary || (process.platform === "win32" ? "the gh stand-in needs a POSIX shell" : false);

let mf;
let url;
let dir;
before(async () => {
  if (skip) return;
  mf = await startBroker({ listen: true });
  url = String(await mf.ready).replace(/\/$/, "");
  dir = await mkdtemp(join(tmpdir(), "coor-bisect-demo-"));
});
after(async () => {
  await mf?.dispose();
  if (dir) await rm(dir, { recursive: true, force: true });
});

test("the bisect demo refuses a repository that is not a throwaway demo repository", () => {
  assert.equal(checkRepo("someone/coor-bisect-demo"), "someone/coor-bisect-demo");
  for (const bad of ["NeoTech/Camcraft", "NeoTech/agent-swarm", "coor-bisect-demo", "a/b/coor-bisect-demo", "", undefined])
    assert.throws(() => checkRepo(bad), /demo repository/);
});

test("the gate lines of a bisect answer are read in test order", () => {
  const [a, b] = ["a".repeat(40), "b".repeat(40)];
  const output = `red post-merge run 5\ngate ${b}: red https://x.invalid/2\ngate ${a}: green (no URL)\ngate ${a}: green https://x.invalid/1\n`;
  assert.deepEqual(gatesOf(output).map((g) => [g.sha, g.state]), [[b, "red"], [a, "green"]]);
});

test("the gate template has the dispatch input and the run name that the bisect needs", async () => {
  const gate = await readFile(new URL("../../demo/red-main-bisect/gate.yml", import.meta.url), "utf8");
  assert.match(gate, /^run-name: gate \$\{\{ inputs\.ref \}\}$/m);
  assert.match(gate, /^ {2}workflow_dispatch:\n {4}inputs:\n {6}ref:$/m);
});

test(
  "demo: the bisect names the third of seven merges one time, and blames no PR when the gate is green on the red head",
  { skip, timeout: 240_000 },
  async () => {
    const origin = join(dir, "origin.git");
    const git = (...args) => execFileSync("git", args, { encoding: "utf8" }).trim();
    git("init", "--quiet", "--bare", "--initial-branch", "main", origin);
    // As the real throwaway repository: main has a README only.
    const identity = ["-c", "user.name=test", "-c", "user.email=test@localhost"];
    const tree = execFileSync("git", ["--git-dir", origin, "mktree"], { input: "", encoding: "utf8" }).trim();
    git("--git-dir", origin, "update-ref", "refs/heads/main", git("--git-dir", origin, ...identity, "commit-tree", tree, "-m", "start"));
    const gh = join(dir, "gh");
    await writeFile(gh, `#!/bin/sh\nexec "${process.execPath}" "${FAKE_GH}" "$@"\n`);
    await chmod(gh, 0o755);
    const env = { ...process.env, FAKE_GH_ORIGIN: origin, FAKE_GH_STATE: join(dir, "gh-state.json") };
    const report = await runDemo({ repo: REPO, origin, bin: BIN, brokerUrl: url, dir, gh, env, poll: 10 });
    checkReport(report);
    // The demo leaves a green base and no PR branch.
    assert.equal(git("--git-dir", origin, "rev-parse", "main"), report.end);
    assert.equal(git("--git-dir", origin, "for-each-ref", "--format=%(refname)", "refs/heads/"), "refs/heads/main");
  },
);
