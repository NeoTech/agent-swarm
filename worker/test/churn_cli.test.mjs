// End-to-end test of NeoTech/agent-swarm#332: the real coor binary lists the Churning box and clears one item; an agent token cannot clear. Local workerd on 127.0.0.1 only. Skipped with a warning when the binary is not built.
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { chmod, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { startBroker } from "./support/broker.mjs";
import { BIN, skip } from "./support/cli_bin.mjs";

const CHANNEL = "example/churn-cli";
let mf, url, dir;
before(async () => {
  if (skip) return;
  mf = await startBroker({ listen: true });
  url = String(await mf.ready).replace(/\/$/, "");
  dir = await mkdtemp(join(tmpdir(), "coor-churn-"));
});
after(async () => {
  await mf?.dispose();
  if (dir) await rm(dir, { recursive: true, force: true });
});

/** A settings folder. The token is the local test identity of worker/src/auth.ts (`dev:<agent>[:<role>]`). It is not a secret. */
async function home(agent, role) {
  const folder = await mkdtemp(join(dir, `${agent}-`));
  await writeFile(
    join(folder, "config.toml"),
    `worker_url = "${url}"\nchannel = "${CHANNEL}"\nagent_id = "${agent}"\n`,
  );
  await writeFile(join(folder, "credentials"), `token = "dev:${agent}:${role}"\n`);
  await chmod(join(folder, "credentials"), 0o600);
  return folder;
}

function coor(folder, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(BIN, args, {
      env: { COOR_HOME: folder, PATH: process.env.PATH ?? "" },
      stdio: ["ignore", "pipe", "pipe"],
    });
    let stdout = "",
      stderr = "";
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
  "coor churn list prints the box; coor churn clear needs an admin; a new short hold shows the key again",
  { skip },
  async () => {
    const worker = await home("worker-one", "worker");
    const admin = await home("ops", "admin");
    const cycle = async () => {
      assert.equal((await coor(worker, ["lease", "take", "5540"])).code, 0);
      const released = await coor(worker, ["lease", "release", "5540", "--reason", "needs a person"]);
      assert.equal(released.code, 0, released.stderr);
    };
    assert.equal((await coor(worker, ["churn", "list"])).stdout, "No lease churns.\n");
    for (let i = 0; i < 3; i++) await cycle();
    let run = await coor(worker, ["churn", "list"]);
    assert.equal(run.code, 0, run.stderr);
    assert.match(run.stdout, /^issue:5540 · 3 cycles · worker-one · last \S+Z · reasons: needs a person \(3\)\n$/);
    run = await coor(worker, ["churn", "list", "--json"]);
    assert.equal(JSON.parse(run.stdout).churn[0].key, "issue:5540");
    run = await coor(worker, ["churn", "clear", "5540"]);
    assert.notEqual(run.code, 0, "an agent token cannot clear");
    assert.match(run.stderr, /403|admin token or a person/);
    run = await coor(admin, ["churn", "clear", "5540"]);
    assert.equal(run.code, 0, run.stderr);
    assert.equal(run.stdout, "Cleared issue:5540 from the Churning box.\n");
    assert.equal((await coor(worker, ["churn", "list"])).stdout, "No lease churns.\n");
    run = await coor(admin, ["churn", "clear", "issue:5540"]);
    assert.equal(run.stdout, "issue:5540 is not in the Churning box. Nothing changed.\n");
    await cycle();
    assert.match((await coor(worker, ["churn", "list"])).stdout, /^issue:5540 · 4 cycles/);
  },
);
