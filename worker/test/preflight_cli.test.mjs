// End-to-end test of NeoTech/agent-swarm#265 and #286: the real `coor preflight` with a usage command (a node script, no shell) against the real Worker in workerd (Miniflare) on 127.0.0.1. Skipped when the binary is not built; no Cloudflare account.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { chmod, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { auth, newNonce, send, startBroker } from "./support/broker.mjs";
import { BIN, skip as noBinary } from "./support/cli_bin.mjs";

const skip = noBinary;
const CHANNEL = "NeoTech/e2e-preflight";
const PASSWORD = randomBytes(32).toString("base64url");
let mf, url, dir;
before(async () => {
  if (skip) return;
  mf = await startBroker({
    listen: true,
    bindings: { COOR_WEB_CONSOLE_VIEW: `viewer:${createHash("sha256").update(PASSWORD).digest("hex")}` },
  });
  url = String(await mf.ready).replace(/\/$/, "");
  dir = await mkdtemp(join(tmpdir(), "coor-preflight-"));
});
after(async () => {
  await mf?.dispose();
  if (dir) await rm(dir, { recursive: true, force: true });
});

/** A settings folder whose host limits always pass, with a claude usage command that prints `line`. The token is the local test identity. */
async function home(agent, line) {
  const folder = await mkdtemp(join(dir, `${agent}-`));
  const usage = join(folder, "usage.mjs");
  await writeFile(usage, `console.log("Usage of this account");\nconsole.log(${JSON.stringify(line)});\n`);
  // A JSON array of plain strings is a TOML array too.
  await writeFile(
    join(folder, "config.toml"),
    `worker_url = "${url}"\nchannel = "${CHANNEL}"\nagent_id = "${agent}"\n\n` +
      "[preflight]\nmin_disk_gb = 0\nmax_load = 1e9\nmin_memory_mb = 0\nmax_swap_percent = 100\n\n" +
      `[preflight.usage.claude]\ncommand = ${JSON.stringify([process.execPath, usage])}\nlimits = ["Current session"]\nrequired = ["Current session"]\n`,
  );
  await writeFile(join(folder, "credentials"), `token = "dev:${agent}"\n`);
  await chmod(join(folder, "credentials"), 0o600);
  return folder;
}

function preflight(folder) {
  return new Promise((resolve, reject) => {
    const child = spawn(BIN, ["preflight"], {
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

async function fleetStatus(agent) {
  const response = await mf.dispatchFetch(`https://localhost/v1/channels/${CHANNEL}/console`, {
    headers: { Authorization: `Basic ${Buffer.from(`viewer:${PASSWORD}`).toString("base64")}` },
  });
  assert.equal(response.status, 200);
  return (await response.json()).agents.find((a) => a.agent_id === agent)?.preflight;
}

test("coor preflight reports the usage result to the broker with the exit codes", { skip }, async () => {
  const waiting = await preflight(await home("pf-wait", "Current session: 99% used"));
  assert.equal(waiting.code, 20, waiting.stderr);
  const source = `claude via ${basename(process.execPath)}`;
  assert.equal(waiting.stdout, `WAIT usage: ${source}: Current session 99% used retry=600\n`);
  assert.match(waiting.stderr, /preflight: usage +WAIT/);
  assert.equal((await fleetStatus("pf-wait")).reason, `usage: ${source}: Current session 99% used`);

  const review = await preflight(await home("pf-review", "Current session: 90% used"));
  assert.equal(review.code, 10, review.stderr);
  assert.equal(review.stdout, "READY review-only\n");

  const folder = await home("pf-full", "Current session: 10% used");
  const ready = await preflight(folder);
  assert.equal(ready.code, 0, ready.stderr);
  assert.equal((await fleetStatus("pf-full")).result, "ready");

  // An operator pause on the broker makes the same host WAIT.
  const base = `${url}/v1/channels/${CHANNEL}`;
  const pause = { kind: "command", command: { cmd: "pause", args: ["pf-full"] }, body: "pause pf-full", to: "all" };
  assert.equal((await send(mf, { ...pause, nonce: newNonce() }, { agent: "operator:admin", base })).status, 201);
  const paused = await preflight(folder);
  assert.equal(paused.code, 20, paused.stderr);
  assert.equal(paused.stdout, "WAIT paused by operator retry=600\n");
  // The report is a status, not a channel message: the log holds only the pause command.
  const log = await (await mf.dispatchFetch(`${base}/messages`, { headers: auth("reader") })).json();
  assert.deepEqual(
    log.messages.map((m) => m.kind),
    ["command"],
  );
});
