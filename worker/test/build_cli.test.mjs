// End-to-end test of NeoTech/agent-swarm#389: the real coor binary takes build slots, waits in the line, writes the result file and releases. Local workerd on 127.0.0.1 only. Skipped with a warning when the binary is not built.
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { chmod, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { startBroker } from "./support/broker.mjs";
import { BIN, skip } from "./support/cli_bin.mjs";

const CHANNEL = "example/build-cli";
let mf, url, dir;
before(async () => {
  if (skip) return;
  mf = await startBroker({ listen: true });
  url = String(await mf.ready).replace(/\/$/, "");
  dir = await mkdtemp(join(tmpdir(), "coor-build-"));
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
    const timer = setTimeout(() => child.kill(), 60000);
    child.on("error", reject);
    child.on("close", (code) => {
      clearTimeout(timer);
      resolve({ code, stdout, stderr });
    });
  });
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

test("coor queue build: take, full, wait in the line with a result file, release, list", { skip }, async () => {
  const report = await fetch(`${url}/v1/channels/${CHANNEL}/host`, {
    method: "POST",
    headers: { Authorization: "Bearer dev:box-agent", "Content-Type": "application/json" },
    body: JSON.stringify({
      host: "box-1",
      measured_at: new Date().toISOString().replace(/\.\d+Z$/, "Z"),
      load_1m: 2,
      cores: 4,
      memory_free_mb: 4096,
      disk_free_mb: 50_000,
      builds: 0,
      build_limit: 1,
      runner: "idle",
      usage: null,
      windows: null,
      capacity: "full",
      endpoint: null,
      reply_to: null,
    }),
  });
  assert.equal(report.status, 200);
  const one = await home("worker-one", "worker");
  const two = await home("worker-two", "worker");
  const result = join(dir, "two-result.json");

  let run = await coor(one, ["queue", "build", "take"]);
  assert.equal(run.code, 0, run.stderr);
  assert.match(run.stdout, /^file:build\/box-1\/1 · host box-1 · slot 1 · lease \S+ · expires \S+Z\n$/);

  run = await coor(two, ["queue", "build", "take"]);
  assert.equal(run.code, 5, "a full fleet without wait is exit 5");

  // worker-two waits; worker-one releases after the first poll; the result file shows waiting, then granted.
  const waiting = coor(two, ["queue", "build", "take", "--wait", "--timeout", "60", "--result-file", result]);
  let seen = null;
  for (let i = 0; i < 50 && seen === null; i++) {
    await sleep(100);
    const text = await readFile(result, "utf8").catch(() => "");
    if (text.includes('"waiting"')) seen = JSON.parse(text);
  }
  assert.deepEqual([seen?.state, seen?.position], ["waiting", 1]);
  run = await coor(one, ["queue", "build", "list"]);
  assert.match(
    run.stdout,
    /^box-1 · 1\/1 used \(max 1\)\n {2}slot 1 · worker-one · until \S+ · age 0h0\dm · limit \S+\nwaiting 1 · worker-two · any host\n$/,
  );
  run = await coor(one, ["queue", "build", "release"]);
  assert.equal(run.stdout, "Released file:build/box-1/1.\n");
  const granted = await waiting;
  assert.equal(granted.code, 0, granted.stderr);
  assert.match(granted.stdout, /^file:build\/box-1\/1 · host box-1/);
  const final = JSON.parse(await readFile(result, "utf8"));
  assert.deepEqual([final.state, final.key, final.host, final.slot], ["granted", "file:build/box-1/1", "box-1", 1]);

  run = await coor(two, ["queue", "build", "release", "--json"]);
  assert.deepEqual(JSON.parse(run.stdout), { released: "file:build/box-1/1", left_queue: false });
  run = await coor(two, ["queue", "build", "release"]);
  assert.equal(run.stdout, "You hold no build slot.\n");
});

test(
  "coor queue build take --wait on a second host: build_held does not free the slot that the caller holds",
  { skip },
  async () => {
    const channel = "example/build-held";
    const report = (host) =>
      fetch(`${url}/v1/channels/${channel}/host`, {
        method: "POST",
        headers: { Authorization: `Bearer dev:agent-${host}`, "Content-Type": "application/json" },
        body: JSON.stringify({
          host,
          measured_at: new Date().toISOString().replace(/\.\d+Z$/, "Z"),
          load_1m: 2,
          cores: 4,
          memory_free_mb: 4096,
          disk_free_mb: 50_000,
          builds: 0,
          build_limit: 1,
          runner: "idle",
          usage: null,
          windows: null,
          capacity: "full",
          endpoint: null,
          reply_to: null,
        }),
      });
    assert.equal((await report("box-1")).status, 200);
    assert.equal((await report("box-2")).status, 200);
    const folder = await home("worker-held", "worker");
    await writeFile(
      join(folder, "config.toml"),
      `worker_url = "${url}"\nchannel = "${channel}"\nagent_id = "worker-held"\n`,
    );
    let run = await coor(folder, ["queue", "build", "take", "--host", "box-1"]);
    assert.equal(run.code, 0, run.stderr);
    run = await coor(folder, ["queue", "build", "take", "--host", "box-2", "--wait", "--timeout", "10"]);
    assert.equal(run.code, 1, "a refusal ends the command");
    assert.match(run.stderr, /build_held/);
    run = await coor(folder, ["queue", "build", "list"]);
    assert.match(run.stdout, /box-1 · 1\/1 used/, "the slot on box-1 is still held");
  },
);
