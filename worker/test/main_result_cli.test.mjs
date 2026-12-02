// End-to-end test of the red-main hold of NeoTech/agent-swarm#190: the real coor CLI binary against the real Worker in workerd (Miniflare). It is skipped, with a warning line, if the binary is not built (`cargo build -p coor`). No Cloudflare account is used.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { chmod, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { startBroker } from "./support/broker.mjs";
import { BIN, skip } from "./support/cli_bin.mjs";

const CHANNEL = "NeoTech/e2e-main-red";
let mf;
let url;
let dir;
before(async () => {
  if (skip) return;
  mf = await startBroker({ listen: true });
  url = String(await mf.ready).replace(/\/$/, "");
  dir = await mkdtemp(join(tmpdir(), "coor-main-red-"));
});
after(async () => {
  await mf?.dispose();
  if (dir) await rm(dir, { recursive: true, force: true });
});

/** A settings folder. The token is the local test identity `dev:<agent>[:<role>]` of worker/src/auth.ts. It is not a secret. */
async function home(agent, role) {
  const folder = await mkdtemp(join(dir, `${agent}-`));
  await writeFile(
    join(folder, "config.toml"),
    `worker_url = "${url}"\nchannel = "${CHANNEL}"\nagent_id = "${agent}"\n`,
  );
  await writeFile(join(folder, "credentials"), `token = "dev:${agent}${role ? `:${role}` : ""}"\n`);
  await chmod(join(folder, "credentials"), 0o600);
  return folder;
}

function coor(folder, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(BIN, args, {
      env: { COOR_HOME: folder, PATH: process.env.PATH ?? "" },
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
const ok = (run) => {
  assert.equal(run.code, 0, run.stderr);
  return JSON.parse(run.stdout);
};

test(
  "CLI and Worker: main-result red holds merges, a worker is refused, main-clear by an admin lifts it",
  { skip },
  async () => {
    const ci = await home("ci-main", "ci-reporter");
    const worker = await home("m5-worker-2");
    const admin = await home("boss", "admin");
    const report = (result, run) => [
      "queue",
      "merge",
      "main-result",
      "--base",
      "main",
      "--head",
      "c".repeat(40),
      "--run",
      String(run),
      "--result",
      result,
    ];
    assert.equal(ok(await coor(ci, report("red", 41))).hold, true);
    const enqueue = ["queue", "merge", "enqueue", "--pr", "7", "--head", "d".repeat(40), "--base", "main"];
    ok(await coor(worker, enqueue));
    const held = await coor(worker, ["queue", "merge", "next"]);
    assert.notEqual(held.code, 0);
    assert.match(held.stderr, /main is red: post-merge run 41/);
    assert.equal(ok(await coor(worker, ["queue", "merge", "list"])).main[0].hold, true);
    assert.notEqual((await coor(worker, report("green", 42))).code, 0, "a worker cannot report");
    const stale = await coor(ci, report("green", 40));
    assert.notEqual(stale.code, 0);
    assert.match(stale.stderr, /stale_result|not newer/);
    const clear = ["queue", "merge", "main-clear", "--base", "main", "--reason", "runner was down"];
    assert.notEqual((await coor(ci, clear)).code, 0, "a ci-reporter cannot clear");
    assert.equal(ok(await coor(admin, clear)).hold, false);
    assert.equal(ok(await coor(worker, ["queue", "merge", "next"])).pr, 7);
  },
);
