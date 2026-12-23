// End-to-end test of the link chain of NeoTech/agent-swarm#188: the real coor CLI binary against the real Worker in workerd (Miniflare). It is skipped, with a warning line, if the binary is not built (`cargo build -p coor`). No Cloudflare account is used.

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
  dir = await mkdtemp(join(tmpdir(), "coor-links-"));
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

test("CLI and Worker: take --branch, renew --pr, queue --branch, and the chain in lease list", { skip }, async () => {
  const channel = "NeoTech/e2e-links";
  const worker = await home("m5-worker-1", channel);
  const taken = ok(await coor(worker, ["lease", "take", "188", "--kind", "fixup", "--branch", "issue/188-link"]));
  assert.deepEqual([taken.kind, taken.branch, taken.pr], ["fixup", "issue/188-link", undefined]);
  // A plain take again keeps the link (the form of an older client).
  assert.equal(ok(await coor(worker, ["lease", "take", "188", "--kind", "fixup"])).branch, "issue/188-link");
  const renewed = ok(await coor(worker, ["lease", "renew", "188", "--pr", "202"]));
  assert.deepEqual(
    [renewed.key, renewed.kind, renewed.branch, renewed.pr],
    ["issue:188", "fixup", "issue/188-link", 202],
  );
  const head = "c".repeat(40);
  const enqueue = ["queue", "merge", "enqueue", "--pr", "202", "--head", head, "--base", "main"];
  ok(await coor(worker, [...enqueue, "--branch", "issue/188-link"]));
  const list = ok(await coor(worker, ["lease", "list"]));
  const lease = list.leases.find((item) => item.key === "issue:188");
  assert.equal(lease.review_slot, null);
  assert.deepEqual([lease.merge_entry.pr, lease.merge_entry.branch], [202, "issue/188-link"]);
  // Issue #427: the sample in `coor lease --help` has the fields of a real answer, and its first example works.
  const help = (await coor(worker, ["lease", "--help"])).stdout;
  const sample = JSON.parse(/\n {2}\{\n[^]*?\n {2}\}\n/.exec(help)[0]);
  assert.deepEqual(Object.keys(sample).sort(), Object.keys(list).sort());
  assert.deepEqual(Object.keys(sample.leases[0]).sort(), Object.keys(lease).sort());
  assert.ok(Array.isArray(list.queue.entries));
  const example = /coor lease list --jq '(.*)'/.exec(help)[1];
  assert.deepEqual(ok(await coor(worker, ["lease", "list", "--jq", example])), ["issue:188"]);
  // NeoTech/agent-swarm#556: file:pr/202 is refused while m5-worker-1 holds issue:188 with pr 202.
  const finisher = await home("m5-worker-2", channel);
  assert.equal((await coor(finisher, ["lease", "take", "file:pr/202", "--pr", "202"])).code, 4);
  ok(await coor(worker, ["lease", "release", "188"]));
  // NeoTech/agent-swarm#425: once issue:188 is released, the job that drives PR 202 holds file:pr/202, linked at the take.
  const driver = ok(await coor(finisher, ["lease", "take", "file:pr/202", "--pr", "202"]));
  assert.deepEqual([driver.key, driver.kind, driver.pr], ["file:pr/202", "file", 202]);
  assert.equal((await coor(worker, ["lease", "take", "file:pr/202", "--pr", "202"])).code, 4, "one driver for one PR");
  const held = ok(await coor(finisher, ["lease", "list"])).leases.find((item) => item.key === "file:pr/202");
  assert.deepEqual([held.pr, held.merge_entry.pr], [202, 202]);
  ok(await coor(finisher, ["lease", "take", "file:pr/203"]));
  assert.equal(ok(await coor(finisher, ["lease", "renew", "file:pr/203", "--pr", "203"])).pr, 203);
  // Bad links are usage errors before any request.
  assert.equal((await coor(worker, ["lease", "renew", "--pr", "3"])).code, 2);
  assert.equal((await coor(worker, ["lease", "take", "7", "--branch", "a..b"])).code, 2);
  assert.equal((await coor(worker, ["lease", "renew", "189", "--pr", "3"])).code, 4, "no lease of issue:189");
});
