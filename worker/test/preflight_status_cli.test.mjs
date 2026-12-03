// End-to-end test of NeoTech/agent-swarm#268 with #265: the real `coor preflight` sets the agent status `waiting` on a WAIT and a READY clears only `waiting`; real Worker in workerd (Miniflare) on 127.0.0.1, no Cloudflare account. Skipped when the binary is not built; the hooks are shell scripts, so Windows skips it.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { chmod, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { startBroker } from "./support/broker.mjs";
import { BIN, skip as noBinary } from "./support/cli_bin.mjs";

const skip = noBinary || (process.platform === "win32" ? "the hooks are shell scripts" : false);
const CHANNEL = "NeoTech/e2e-preflight-status";
const PASSWORD = randomBytes(32).toString("base64url");
let mf, url, dir;
before(async () => {
  if (skip) return;
  mf = await startBroker({
    listen: true,
    bindings: { COOR_WEB_CONSOLE_VIEW: `viewer:${createHash("sha256").update(PASSWORD).digest("hex")}` },
  });
  url = String(await mf.ready).replace(/\/$/, "");
  dir = await mkdtemp(join(tmpdir(), "coor-preflight-status-"));
});
after(async () => {
  await mf?.dispose();
  if (dir) await rm(dir, { recursive: true, force: true });
});

/** A settings folder whose host limits always pass. `hook(line)` makes the project hook print `line`. */
async function home(agent) {
  const folder = await mkdtemp(join(dir, `${agent}-`));
  const script = join(folder, "hook.sh");
  await writeFile(
    join(folder, "config.toml"),
    `worker_url = "${url}"\nchannel = "${CHANNEL}"\nagent_id = "${agent}"\npreflight_hook = "${script}"\n\n` +
      "[preflight]\nmin_disk_gb = 0\nmax_load = 1e9\nmin_memory_mb = 0\nmax_swap_percent = 100\n",
  );
  await writeFile(join(folder, "credentials"), `token = "dev:${agent}"\n`);
  await chmod(join(folder, "credentials"), 0o600);
  const hook = async (line) => {
    await writeFile(script, `#!/bin/sh\necho '${line}'\n`);
    await chmod(script, 0o700);
  };
  return { folder, hook };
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

async function statusOf(agent) {
  const response = await mf.dispatchFetch(`https://localhost/v1/channels/${CHANNEL}/console`, {
    headers: { Authorization: `Basic ${Buffer.from(`viewer:${PASSWORD}`).toString("base64")}` },
  });
  assert.equal(response.status, 200);
  return (await response.json()).agents.find((a) => a.agent_id === agent)?.status ?? null;
}

test("coor preflight sets waiting while it blocks and clears it on READY", { skip }, async () => {
  const { folder, hook } = await home("pfs-loop");
  await hook("WAIT no build slot retry=600");
  const waiting = await coor(folder, ["preflight"]);
  assert.equal(waiting.code, 20, waiting.stderr);
  assert.equal(waiting.stdout, "WAIT no build slot retry=600\n");
  assert.doesNotMatch(waiting.stderr, /could not report/);
  let status = await statusOf("pfs-loop");
  assert.equal(status.state, "waiting");
  assert.equal(status.text, "preflight WAIT: no build slot");

  await hook("READY review-only");
  const ready = await coor(folder, ["preflight"]);
  assert.equal(ready.code, 10, ready.stderr);
  assert.doesNotMatch(ready.stderr, /could not report/);
  status = await statusOf("pfs-loop");
  assert.equal(status.state, null);
  assert.equal(status.text, null);
});

test("a READY preflight does not clear a status that is not waiting", { skip }, async () => {
  const { folder, hook } = await home("pfs-held");
  assert.equal((await coor(folder, ["status", "set", "stopped", "--text", "HOLD from maintainer"])).code, 0);
  await hook("READY full");
  const ready = await coor(folder, ["preflight"]);
  assert.equal(ready.code, 0, ready.stderr);
  const status = await statusOf("pfs-held");
  assert.equal(status.state, "stopped");
  assert.equal(status.text, "HOLD from maintainer");
});

test("coor preflight --no-report does not change the status", { skip }, async () => {
  const { folder, hook } = await home("pfs-local");
  await hook("WAIT no build slot");
  const local = await coor(folder, ["preflight", "--no-report"]);
  assert.equal(local.code, 20, local.stderr);
  assert.equal(await statusOf("pfs-local"), null);
});
