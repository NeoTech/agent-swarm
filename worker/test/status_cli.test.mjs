// End-to-end test of NeoTech/agent-swarm#268: the real coor binary sets its status, and `coor monitor` sets stopped on HOLD and clears it on GO; local workerd on 127.0.0.1 only. Skipped with a warning when the binary is not built.
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { chmod, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { startBroker } from "./support/broker.mjs";
import { BIN, skip } from "./support/cli_bin.mjs";

const password = randomBytes(32).toString("hex");
let mf, url, dir;
before(async () => {
  if (skip) return;
  const viewer = `viewer:${createHash("sha256").update(password).digest("hex")}`;
  mf = await startBroker({ listen: true, bindings: { COOR_WEB_CONSOLE_VIEW: viewer } });
  url = String(await mf.ready).replace(/\/$/, "");
  dir = await mkdtemp(join(tmpdir(), "coor-status-"));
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

async function statusOf(channel, agent) {
  const headers = { Authorization: `Basic ${Buffer.from(`viewer:${password}`).toString("base64")}` };
  const answer = await mf.dispatchFetch(`https://localhost/v1/channels/${channel}/console?after=0`, { headers });
  assert.equal(answer.status, 200);
  return (await answer.json()).agents.find((a) => a.agent_id === agent)?.status ?? null;
}

test("coor status set and clear change the status of the agent of the token", { skip }, async () => {
  const channel = "example/status-cli";
  const folder = await home("loop-one", channel);
  let run = await coor(folder, ["status", "set", "limited", "--until", "+30m", "--last-result", "RESULT: DONE x"]);
  assert.equal(run.code, 0, run.stderr);
  assert.equal(run.stdout, "Status: limited\n");
  let status = await statusOf(channel, "loop-one");
  assert.equal(status.state, "limited");
  assert.equal(status.last_result, "RESULT: DONE x");
  assert.ok(Date.parse(status.until) > Date.now());
  run = await coor(folder, ["status", "clear", "--only", "stopped"]);
  assert.equal(run.stdout, "Status not changed.\n");
  run = await coor(folder, ["status", "clear"]);
  assert.equal(run.stdout, "Status cleared.\n");
  status = await statusOf(channel, "loop-one");
  assert.equal(status.state, null);
  assert.equal(status.last_result, "RESULT: DONE x");
  run = await coor(folder, ["status", "set", "napping"]);
  assert.equal(run.code, 2, run.stderr);
});

test("coor monitor sets stopped on a HOLD with the sender and clears it on GO", { skip }, async () => {
  const channel = "example/status-hold";
  const maintainer = await home("maintainer", channel);
  const worker = await home("worker-one", channel);
  assert.equal((await coor(worker, ["status", "set", "session"])).code, 0);
  for (const [body, want] of [
    ["HOLD: wait for the release", { state: "stopped", text: "HOLD from maintainer" }],
    ["GO", { state: null, text: null }],
  ]) {
    const sent = await coor(maintainer, ["send", "--to", "worker-one", body]);
    assert.equal(sent.code, 0, sent.stderr);
    const seq = JSON.parse(sent.stdout).seq;
    const read = await coor(worker, ["monitor", "--once", "--from", String(seq - 1)]);
    assert.equal(read.code, 0, read.stderr);
    assert.equal(JSON.parse(read.stdout).body, body);
    assert.equal(read.stderr, "");
    const status = await statusOf(channel, "worker-one");
    assert.equal(status.state, want.state, body);
    assert.equal(status.text, want.text, body);
  }
});
