// End-to-end test of the merge order by dependency of NeoTech/agent-swarm#186: the real coor CLI binary against the real Worker in workerd (Miniflare). It is skipped, with a warning line, if the binary is not built (`cargo build -p coor`). No Cloudflare account is used.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { chmod, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { startBroker } from "./support/broker.mjs";
import { BIN, skip } from "./support/cli_bin.mjs";

let mf;
let url;
let dir;
before(async () => {
  if (skip) return;
  mf = await startBroker({ listen: true });
  url = String(await mf.ready).replace(/\/$/, "");
  dir = await mkdtemp(join(tmpdir(), "coor-order-"));
});
after(async () => {
  await mf?.dispose();
  if (dir) await rm(dir, { recursive: true, force: true });
});

/** A settings folder for one agent. The token is the local test identity of worker/src/auth.ts. It is not a secret. */
async function home(agent, channel) {
  const folder = await mkdtemp(join(dir, `${agent}-`));
  await writeFile(
    join(folder, "config.toml"),
    `worker_url = "${url}"\nchannel = "${channel}"\nagent_id = "${agent}"\n`,
  );
  await writeFile(join(folder, "credentials"), `token = "dev:${agent}"\n`);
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

test("CLI and Worker: merge enqueue --after orders the queue and list shows waits_for", { skip }, async () => {
  const worker = await home("m5-worker-2", "NeoTech/e2e-order");
  const enqueue = (pr, ...rest) => [
    "queue",
    "merge",
    "enqueue",
    "--pr",
    String(pr),
    "--head",
    "d".repeat(40),
    "--base",
    "main",
    ...rest,
  ];
  const child = ok(await coor(worker, enqueue(20, "--after", "10,11", "--after", "12")));
  assert.deepEqual(child.after, [10, 11, 12]);
  ok(await coor(worker, enqueue(10)));
  const list = ok(await coor(worker, ["queue", "merge", "list"]));
  assert.deepEqual(list.entries.find((e) => e.pr === 20).waits_for, [10]);
  assert.equal("waits_for" in list.entries.find((e) => e.pr === 10), false);
  assert.equal(ok(await coor(worker, ["queue", "merge", "next", "--base", "main"])).pr, 10);
  // A cycle is a broker refusal (400), not a usage error.
  const cycle = await coor(worker, enqueue(12, "--after", "20"));
  assert.notEqual(cycle.code, 0);
  assert.match(cycle.stderr, /bad_dependency|cycle/);
  assert.equal((await coor(worker, enqueue(30, "--after", "30,x"))).code, 2);
});
