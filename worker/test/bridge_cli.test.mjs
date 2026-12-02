// End-to-end test of `coor bridge github` (NeoTech/agent-swarm#202): the real coor binary with a real `bridge` token, a fake GitHub CLI (COOR_GH) and the real Worker in workerd (Miniflare). It is skipped, with a warning line, if the binary is not built. No Cloudflare account and no GitHub.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { chmod, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { issueToken, startTokenBroker } from "./support/tokens.mjs";
import { BIN, skip as noBinary } from "./support/cli_bin.mjs";

const skip = noBinary || (process.platform === "win32" ? "the fake gh is a POSIX script" : false);
const CHANNEL = "NeoTech/Camcraft";
let broker;
let url;
let dir;
before(async () => {
  if (skip) return;
  broker = await startTokenBroker({ listen: true });
  url = String(await broker.mf.ready).replace(/\/$/, "");
  dir = await mkdtemp(join(tmpdir(), "coor-bridge-"));
});
after(async () => {
  await broker?.mf.dispose();
  if (dir) await rm(dir, { recursive: true, force: true });
});

/** A settings folder for one agent with a real token (mode 0600). */
async function home(agent, token) {
  const folder = await mkdtemp(join(dir, `${agent}-`));
  await writeFile(
    join(folder, "config.toml"),
    `worker_url = "${url}"\nchannel = "${CHANNEL}"\nagent_id = "${agent}"\n`,
  );
  await writeFile(join(folder, "credentials"), `token = "${token}"\n`);
  await chmod(join(folder, "credentials"), 0o600);
  return folder;
}

/** A fake GitHub CLI: it prints issues.json for `issue list`, prs.json for `pr list`, and fails for each other call. */
async function fakeGh() {
  const script = join(dir, "gh");
  await writeFile(
    script,
    `#!/usr/bin/env node
const fs = require("node:fs");
const path = require("node:path");
const kind = process.argv[2];
if (kind !== "issue" && kind !== "pr") { process.stderr.write("fake gh: no " + kind + "\\n"); process.exit(1); }
process.stdout.write(fs.readFileSync(path.join(${JSON.stringify(dir)}, kind + "s.json"), "utf8"));
`,
  );
  await chmod(script, 0o755);
  return script;
}

const hoursAgo = (hours) => new Date(Date.now() - hours * 3600 * 1000).toISOString();
const comment = (login, association, body, hours) => ({
  author: { login },
  authorAssociation: association,
  body,
  createdAt: hoursAgo(hours),
});
const issue = (number, comments) => ({ number, createdAt: hoursAgo(100), labels: [], comments });

async function github(issues, prs = []) {
  await writeFile(join(dir, "issues.json"), JSON.stringify(issues));
  await writeFile(join(dir, "prs.json"), JSON.stringify(prs));
}

function coor(folder, args, gh) {
  return new Promise((resolve, reject) => {
    const child = spawn(BIN, args, {
      env: { COOR_HOME: folder, PATH: process.env.PATH ?? "", ...(gh ? { COOR_GH: gh } : {}) },
      stdio: ["ignore", "pipe", "pipe"],
    });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (chunk) => (stdout += chunk));
    child.stderr.on("data", (chunk) => (stderr += chunk));
    const timer = setTimeout(() => child.kill(), 30000);
    child.on("error", reject);
    child.on("close", (code) => {
      clearTimeout(timer);
      resolve({ code, stdout, stderr });
    });
  });
}

test(
  "coor bridge github holds an outside claim, a coor agent gets held, and the lease ends with the claim",
  { skip },
  async () => {
    const { mf, secret } = broker;
    const bridgeToken = (await issueToken(mf, secret, "gh-bridge", "bridge")).token;
    const workerToken = (await issueToken(mf, secret, "m5-worker-1", "worker")).token;
    const bridgeHome = await home("gh-bridge", bridgeToken);
    const workerHome = await home("m5-worker-1", workerToken);
    const gh = await fakeGh();
    const bridge = ["bridge", "github", "--repo", "example/outside", "--once"];
    await github(
      [
        issue(7, [comment("Sam", "NONE", "/claim I work on this", 2)]),
        issue(8, [comment("lead", "COLLABORATOR", "claimed: lead-agent · plan: x", 2)]),
      ],
      [{ number: 70, author: { login: "sam" }, headRefName: "sam/fix-7", title: "Fix", body: "Fixes #7" }],
    );

    // A dry run changes no lease.
    const dry = await coor(bridgeHome, [...bridge, "--dry-run"], gh);
    assert.equal(dry.code, 0, dry.stderr);
    assert.match(dry.stdout, /would hold issue:7 for github:sam/);
    const empty = JSON.parse((await coor(workerHome, ["lease", "list"])).stdout);
    assert.equal(empty.leases.length, 0);

    const first = await coor(bridgeHome, bridge, gh);
    assert.equal(first.code, 0, first.stderr);
    assert.match(
      first.stdout,
      /hold issue:7 for github:sam: a comment in the last 48 h, pull request 70 \(sam\/fix-7\)/,
    );
    assert.match(first.stdout, /1 live claims, 1 held, 0 released, 0 refused/);
    const list = JSON.parse((await coor(workerHome, ["lease", "list"])).stdout);
    assert.deepEqual(
      list.leases.map((l) => [l.key, l.holder, l.pr, l.branch]),
      [["issue:7", "github:sam", 70, "sam/fix-7"]],
    );

    // The coor agent gets the usual held answer.
    const refused = await coor(workerHome, ["lease", "take", "7"]);
    assert.notEqual(refused.code, 0);
    assert.match(refused.stderr, /github:sam/);

    // The bridge token can do nothing else.
    const sent = await coor(bridgeHome, ["send", "hello"]);
    assert.notEqual(sent.code, 0);
    assert.match(sent.stderr, /forbidden/);
    // A worker token cannot run the bridge.
    const wrongRole = await coor(workerHome, bridge, gh);
    assert.notEqual(wrongRole.code, 0);
    assert.match(wrongRole.stderr, /forbidden/);

    // The claimant withdraws: the next pass ends the lease, and the coor agent can take the issue.
    await github([
      issue(7, [comment("sam", "NONE", "/claim I work on this", 3), comment("sam", "NONE", "unclaim: no time", 1)]),
    ]);
    const second = await coor(bridgeHome, bridge, gh);
    assert.equal(second.code, 0, second.stderr);
    assert.match(second.stdout, /release issue:7 of github:sam: the claim ended/);
    assert.equal((await coor(workerHome, ["lease", "take", "7"])).code, 0);

    // Never leak: no token and no admin secret in any output.
    for (const run of [dry, first, refused, sent, wrongRole, second])
      for (const text of [run.stdout, run.stderr])
        for (const value of [bridgeToken, workerToken, secret]) assert.ok(!text.includes(value));
    for (const value of [bridgeToken, workerToken, secret]) assert.ok(!broker.console().includes(value));
  },
);
